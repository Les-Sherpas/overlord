//! `overlord subject depend|block|block-rule`: the verbs that record why an agent stopped
//! (docs/specs/2026-12-17-agent-idleness.md):
//! - `subject depend --slug S --on T --reason R` (or `--clear`): a task link, S waits on task T.
//! - `subject block --slug S --case C …` (or `--clear B<id>`): a Blockers card, a named wait (`timeout` included) or a
//!   probe wait.
//! - `subject park --slug S --owner O --condition C …`: a parked card, a hold only its owner ends. The main session's
//!   and the user's alone (access class `Main`): a ticket session never parks, it waits on a condition or a `timeout`.
//! - hidden `subject block-rule`: the guard extension's record of a refusal, stdin `{slug, rule, call, reason}`.
//! - hidden `subject clear-rule`: the guard extension's end of those records, once the session moved on (a tool call
//!   gated after the refusal succeeded, or its turn ended).
//!
//! The holder of S declares for S; the main session, and the user, for any slug.

use std::collections::BTreeMap;

use overlord_core::jobs::USER_SENDER;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, LeafKind, Output, Registry};
use crate::caller::{
    Caller, Gate, proven_spawned, require_main_or_user, require_session, sender_of,
};
use crate::conditions::catalog::CATALOG;
use crate::conditions::watch::{
    Condition, Review, check_params, lookup, park_refusal, parse_args, run_with_token, target_of,
};
use crate::config::stored::{PROBE_TIMEOUT_SECONDS, PROBE_TIMEOUT_SETTING};
use crate::idleness::cases::{
    Case, Interpreter, TargetRule, check_probe, check_target, parse_datetime, parse_every,
    parse_timeout, parse_window,
};
use crate::idleness::local_jobs::{self, LocalJobs};
use crate::idleness::probes::ProbeRun;
use crate::idleness::readers::sha_in_overlord;
use crate::idleness::records::{
    ClearMessage, Clearer, LinkClear, LinkDelivery, LinkDispatch, clear_blocker, clear_link_by_id,
    clear_link_by_pair, clear_managed_watch, hand_clear_last_hold, live_other_holder, may_clear,
};
use crate::idleness::wake;
use crate::notice::{RpcNotify, tell};
use crate::rpc::backend::Backend;
use crate::store::blockers::{self, BlockerKind, NewBlocker, NewProbe};
use crate::store::nudges::{Nudge, nudge_once};
use crate::store::sessions::{find_session, main_name};
use crate::store::stored::stored_int;
use crate::store::task_deps;
use crate::store::task_links;
use crate::store::tickets::{open_of_session, record_of};
use crate::store::tokens::{issue_condition_token, revoke_token};

/// Who is calling, and whether that caller may declare for any slug.
struct Actor {
    name: String,
    /// The main session or the user.
    any_slug: bool,
    user: bool,
}

/// Whose declaration it is: `--session`, else the caller's own. A spawned session names another only as the main
/// session.
fn wait_session(db: &Db, key: &str, given: Option<&str>, caller: &Caller) -> Result<String, Error> {
    let Some(given) = given else {
        return Ok(sender_of(caller)
            .map_err(|_| {
                Error::refused(
                    "this call is not proven to be a session: run it through overlordd with the session's own token, or as the user pass `--session <name>`",
                )
            })?
            .session);
    };
    if let Some(proven) = proven_spawned(caller)
        && given != proven
        && proven != main_name(db, key)?
    {
        return Err(Error::refused(format!(
            "{proven} declares only for its own ticket: only the main session or the user sets {given}'s"
        )));
    }
    Ok(given.to_owned())
}

/// `--session`, else the caller's own session (`wait_session`); a caller that is no session is the user.
fn actor(db: &Db, key: &str, given: Option<&str>, caller: &Caller) -> Result<Actor, Error> {
    if given.is_none() && caller.claimed_session().is_none() {
        return Ok(Actor {
            name: USER_SENDER.to_owned(),
            any_slug: true,
            user: true,
        });
    }
    let name = wait_session(db, key, given, caller)?;
    let any_slug = main_name(db, key)? == name;
    Ok(Actor {
        name,
        any_slug,
        user: false,
    })
}

/// Refused unless `who` may declare for the open ticket `slug`: its holder, the main session or the user.
fn require_declarer(db: &Db, key: &str, slug: &str, who: &Actor) -> Result<(), Error> {
    let record = record_of(db, key, slug)?;
    if !record.is_open() {
        return Err(Error::refused(format!(
            "{slug} is closed: a closed ticket never reopens. Declare for an open ticket, or for none"
        )));
    }
    if !who.any_slug && record.session.as_deref() != Some(who.name.as_str()) {
        return Err(Error::refused(format!(
            "{slug} is held by {}, not {}: declare only for your own ticket, or ask the main session to",
            record.session.as_deref().unwrap_or("nobody"),
            who.name
        )));
    }
    Ok(())
}

fn dep_json(d: &task_deps::DepRow) -> Value {
    json!({
        "id": format!("B{}", d.card_id),
        "slug": d.slug,
        "on_slug": d.on_slug,
        "reason": d.reason,
        "declared_by": d.declared_by,
        "declared_ts": d.declared_ts,
        "resolved_ts": d.resolved_ts,
        "resolved_by": d.resolved_by,
        "outcome": d.outcome,
        "woken_ts": d.woken_ts,
    })
}

/// `subject depend`: link `--slug` to the task it waits on, or with `--clear` drop the link (the main session's or the
/// user's: the live holder is told, as by `blocker clear`).
async fn depend(mut ctx: Ctx) -> Result<Output, Error> {
    if !ctx.args.flag("clear") {
        return declare_dep(&ctx);
    }
    let k = Keyed::of(&mut ctx)?;
    let cleared = {
        let (slug, on) = (ctx.required("slug")?, ctx.required("on")?);
        let db = k.db();
        clear_link_by_pair(
            &db,
            &k.key,
            (slug, on),
            link_dispatch(&ctx),
            ctx.now,
            || {
                let who = actor(&db, &k.key, ctx.args.str("session"), &k.caller)?;
                if !who.any_slug {
                    return Err(Error::refused(format!(
                        "{} cannot drop a task link: only the main session does. Ask it to run `subject_depend --clear` for {slug} --on {on}",
                        who.name
                    )));
                }
                Ok(who.name)
            },
        )?
    };
    let resolved = cleared.is_some();
    if let Some(cleared) = cleared {
        deliver_link(&mut ctx, &k, cleared).await?;
    }
    Ok(Output::Json(json!({ "resolved": resolved })))
}

fn declare_dep(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let who = actor(db, key, ctx.args.str("session"), &ctx.caller())?;
    let on = ctx.required("on")?;
    require_declarer(db, key, slug, &who)?;
    let reason = ctx.args.str("reason").unwrap_or("");
    let dep = task_deps::declare(db, key, slug, on, reason, &who.name, ctx.now)?;
    Ok(Output::Json(json!({ "dep": dep_json(&dep) })))
}

fn link_dispatch(ctx: &Ctx) -> LinkDispatch<'_> {
    LinkDispatch::Cli(ctx.rpc.as_ref().map(|_| ctx.clock.as_ref()))
}

async fn deliver_link(
    ctx: &mut Ctx,
    k: &Keyed,
    delivery: LinkDelivery,
) -> Result<(Option<String>, bool), Error> {
    let told = if delivery.unavailable || delivery.claim.is_some() {
        let rpc = ctx.rpc()?;
        match delivery.claim {
            Some(claim) => {
                wake::deliver(&k.db, ctx.clock.as_ref(), &RpcNotify::new(rpc), claim).await?
            }
            None => None,
        }
    } else {
        None
    };
    Ok((told, delivery.last_hold))
}

/// The entry a hand clear ended, as [`HandClear::read`] reads it.
struct HandClearOf<'a> {
    slug: &'a str,
    /// Its `B<n>`.
    id: &'a str,
    prose: &'a str,
    /// A wait or parked card, or a task link: what keeps a merged ticket open (`autoclose::nothing_holds`).
    hold: bool,
}

/// A hold of a ticket ended by someone other than its holder (the main session, the user), read right after the clear:
/// who to tell and whether it was the ticket's last hold. Autoclose (only while `subjects.auto-close` is on) keeps the
/// ticket open until its holder takes a turn after such a clear (`idleness::autoclose`), so the holder is told, which
/// gives it that turn.
struct HandClear {
    /// The live session holding the ticket, when it is not the clearer.
    holder: Option<String>,
    slug: String,
    id: String,
    /// Who cleared it, as the notice's sender.
    from: String,
    message: ClearMessage,
    /// The entry was a hold and nothing holds the open ticket now: every pull request merged, no other hold.
    last_hold: bool,
}

impl HandClear {
    /// Read the clear of `entry` by `by` (`from` as the notice's sender), saying `reason` when one was given.
    fn read(
        db: &Db,
        key: &str,
        entry: &HandClearOf<'_>,
        (by, from): (&str, &str),
        reason: Option<&str>,
        now: f64,
    ) -> Result<HandClear, Error> {
        let record = record_of(db, key, entry.slug)?;
        let last_hold = hand_clear_last_hold(db, key, &record, entry.hold, now)?;
        let holder = live_other_holder(db, key, record.session, by)?;
        Ok(HandClear {
            holder,
            slug: entry.slug.to_owned(),
            id: entry.id.to_owned(),
            from: from.to_owned(),
            message: ClearMessage::new(entry.id, entry.prose, from, reason, last_hold),
            last_hold,
        })
    }

    /// Tell the live holder, if any: `[<slug>] B<n> cleared by <who>`. The session told, or `None` when there was none
    /// or the tell failed (logged: the clear stands).
    async fn tell(&self, rpc: std::sync::Arc<dyn Backend>, key: &str) -> Option<String> {
        let session = self.holder.as_deref()?;
        let notice = self.message.notice(&self.slug, &self.from);
        match tell(&RpcNotify::new(rpc), session, &notice).await {
            Ok(()) => Some(session.to_owned()),
            Err(e) => {
                tracing::info!("clear: {key} {}: tell {session}: {}", self.id, e.message());
                None
            }
        }
    }
}

/// `B12` or `12` as a card id.
fn card_id(text: &str) -> Result<i64, Error> {
    text.trim()
        .trim_start_matches(['B', 'b'])
        .parse()
        .map_err(|_| {
            Error::refused(format!(
                "a card id is written as `subject_show` prints it, like B12, not `{text}`"
            ))
        })
}

/// `subject block --clear B<id>`: end a card of `slug`. When `who` is the main session or the user, the live holder is
/// to be told: the [`HandClear`] that comes back.
fn clear(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    id_text: &str,
) -> Result<(Output, Option<ClearDelivery>), Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let id = card_id(id_text)?;
    let row = blockers::get(db, key, id)?
        .filter(|r| r.slug == slug)
        .ok_or_else(|| {
            Error::refused(format!(
                "{slug} has no card B{id}: `subject_show` lists its cards"
            ))
        })?;
    let by = if who.user {
        Clearer::User
    } else {
        Clearer::Session(&who.name)
    };
    if who.any_slug
        && let Some(clear) = clear_managed_watch(
            db,
            key,
            &row,
            by,
            LinkClear {
                by: &who.name,
                from: &who.name,
                outcome: Some("cleared"),
                reason: None,
                delivery: link_dispatch(ctx),
                now: ctx.now,
            },
        )?
    {
        return Ok((
            Output::Json(json!({ "cleared": true })),
            Some(ClearDelivery::Link(clear.delivery)),
        ));
    }
    may_clear(db, key, &row, by)?;
    let cleared = blockers::clear(db, key, id, &who.name, "cleared", ctx.now)?;
    let hand = if cleared && who.any_slug {
        Some(HandClear::read(
            db,
            key,
            &HandClearOf {
                slug,
                id: &format!("B{id}"),
                prose: &row.prose,
                hold: matches!(row.kind, BlockerKind::Wait | BlockerKind::Parked),
            },
            (&who.name, &who.name),
            None,
            ctx.now,
        )?)
    } else {
        None
    };
    Ok((
        Output::Json(json!({ "cleared": cleared })),
        hand.map(ClearDelivery::Card),
    ))
}

/// The pull request `url` names, as `(owner/repo lowercased, number)`.
fn pr_of(url: &str) -> Option<(String, i64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, repo, kind, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (kind == "pull").then_some(())?;
    Some((format!("{owner}/{repo}").to_lowercase(), n.parse().ok()?))
}

/// The fixed sentence a built-in case's card shows.
fn prose_of(case: &Case, target: Option<&str>) -> String {
    let t = target.unwrap_or("");
    match case {
        Case::PrChecksDone => match target {
            Some(t) => format!("Waits for the checks on {t} to finish"),
            None => "Waits for the checks on its pull request to finish".to_owned(),
        },
        Case::TrunkChecksDone => {
            format!("Waits for the checks on the merge commit of {t} to finish")
        }
        Case::RunDone => format!("Waits for the run {t} to finish"),
        Case::PrMerged => "Waits for its pull request to merge".to_owned(),
        Case::OutsidePrMerged => format!("Waits for {t} to merge"),
        Case::NodeOnline => format!("Waits for node {t} to come back online"),
        Case::OverlordLive => format!("Waits for Overlord commit {t} to be live"),
        Case::DatetimeReached => format!("Waits until {t}"),
        Case::WindowOpened => format!("Waits for the window {t} to open"),
        Case::Timeout => format!("Waits {t}, then its session looks again"),
        Case::LocalJobsDone => "Waits for its sub-agents and background jobs to settle".to_owned(),
        Case::SlackReply => "Waits for a Slack reply".to_owned(),
        Case::Probe(name) => format!("Waits for {name}"),
    }
}

/// The checks a built-in case needs beyond the syntax of its target; the target is returned as it is stored (a
/// default filled in).
fn check_case(
    db: &Db,
    key: &str,
    slug: &str,
    case: &Case,
    target: Option<String>,
    sha_known: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, Error> {
    match case {
        Case::OutsidePrMerged => {
            let url = target.as_deref().unwrap_or("");
            if let Some((repo, pr)) = pr_of(url)
                && let Some(owner) = task_links::owner(db, key, &repo, pr)?
            {
                if owner == slug {
                    return Err(Error::refused(format!(
                        "that PR is {slug}'s own: wait for its checks with `--case pr-checks-done`, or for its merge with `--case pr-merged`"
                    )));
                }
                // A closed ticket never closes the link: waiting on it never resolves, so the PR is outside.
                if record_of(db, key, &owner)?.is_open() {
                    return Err(Error::refused(format!(
                        "that PR belongs to {owner}: `subject_depend --on {owner}`"
                    )));
                }
            }
            Ok(target)
        }
        Case::PrChecksDone if target.is_none() => {
            let open: Vec<_> = task_links::recorded(db, key, slug)?
                .into_iter()
                .filter(|p| p.open)
                .map(|p| format!("https://github.com/{}/pull/{}", p.repo, p.number))
                .collect();
            if open.len() > 1 {
                return Err(Error::refused(format!(
                    "{slug} has {} open pull requests: pass `--target` with one of {}",
                    open.len(),
                    open.join(", ")
                )));
            }
            if open.is_empty() {
                return Err(Error::refused(format!(
                    "{slug} has no open pull request to watch: pass `--target` with the pull request's URL, or open it first"
                )));
            }
            Ok(open.into_iter().next())
        }
        Case::NodeOnline => {
            let node = target.as_deref().unwrap_or("");
            if !crate::node::registry::is_live_name(db, node)? {
                return Err(Error::refused(format!(
                    "`node-online {node}`: no node of that name is enrolled (`overlord node list`), so it never comes online"
                )));
            }
            Ok(target)
        }
        Case::OverlordLive => {
            let sha = target.as_deref().unwrap_or("");
            if !sha_known(sha) {
                return Err(Error::refused(format!(
                    "`overlord-live {sha}`: {} has no such commit on GitHub, and a sha is only ever read there. Wait on the pull request that carries it instead: `--case outside-pr-merged --target <its URL>`",
                    overlord_core::version::RELEASE_REPO
                )));
            }
            Ok(target)
        }
        _ => Ok(target),
    }
}

fn require<'a>(ctx: &'a Ctx, what: &str, case: &str) -> Result<&'a str, Error> {
    ctx.args
        .str(what)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::refused(format!("`--case {case}` needs `--{what}`")))
}

fn card(id: i64, fresh: bool) -> Output {
    Output::Json(json!({ "id": format!("B{id}"), "new": fresh }))
}

/// A condition a card watches, resolved and checked, before its first run.
struct Watch {
    condition: Condition,
    args: BTreeMap<String, String>,
    first_ts: f64,
    every_s: f64,
}

impl Watch {
    /// The card's `next_ts`: a runnable condition is due at `first_ts`; one awaiting its review is not run.
    fn next_ts(&self) -> Option<f64> {
        self.condition.runnable().then_some(self.first_ts)
    }

    fn target(&self) -> Option<String> {
        target_of(&self.args)
    }

    fn card_name(&self) -> String {
        Case::Probe(self.condition.name.clone()).name()
    }

    /// `pr-merged (pr=https://…)`: what a wait card says it waits for.
    fn words(&self) -> String {
        let args: Vec<String> = self.args.iter().map(|(k, v)| format!("{k}={v}")).collect();
        if args.is_empty() {
            self.condition.title.clone()
        } else {
            format!("{} ({})", self.condition.title, args.join(", "))
        }
    }
}

fn catalog_names() -> String {
    CATALOG
        .iter()
        .map(|t| t.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The params of a proposed custom condition: lowercase words joined by `-`, each read by its script as
/// `COND_<PARAM>`.
fn check_param_names(params: &[String]) -> Result<(), Error> {
    for param in params {
        let shaped = param.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && param
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !shaped {
            return Err(Error::refused(format!(
                "--params `{param}` must be lowercase words joined by `-`, like pr or min-version"
            )));
        }
    }
    let mut sorted: Vec<&String> = params.iter().collect();
    sorted.sort();
    sorted.dedup();
    if sorted.len() != params.len() {
        return Err(Error::refused("--params names a param twice"));
    }
    Ok(())
}

/// The condition `name` a card watches, with its arguments and schedule. A name no condition holds is a proposal
/// when `--script` comes with it: the script is stored `pending` and the main session is asked to read it; the card
/// waits for the verdict without running. A rejected condition, a catalog tool given a script, another script under
/// a stored name, and arguments that are not the condition's params are refused.
fn resolve_watch(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    name: &str,
    every_default: &str,
) -> Result<Watch, Error> {
    if name == "session-turn-started" {
        return Err(Error::refused(
            "the `session-turn-started` wait was removed: never watch another session's turn. A message wakes you, \
             but is not a stop record. Ask the main session to confirm a `question` with `for_ticket` or an approved \
             watched condition on your ticket before you end your turn. Wait on the result, not the session",
        ));
    }
    let (db, key) = (ctx.db()?, ctx.key()?);
    let script = ctx.args.str("script");
    let every = ctx
        .args
        .str("every")
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .unwrap_or(every_default);
    let mut condition = lookup(db, key, name)?;
    if condition.is_none() {
        let Some(script) = script else {
            return Err(Error::refused(format!(
                "no condition named `{name}`. The catalog has {}. To use your own, propose it with `--script` (a `#!` line: bash, sh, python3 or bun), `--title`, `--description` and `--params`: the main session reads it first",
                catalog_names()
            )));
        };
        let title = require(ctx, "title", "probe")?;
        if title.contains('\n') {
            return Err(Error::refused("--title is one line"));
        }
        let description = require(ctx, "description", "probe")?;
        let spec = check_probe(name, description, script, None, every, ctx.now)?;
        // Shell is discouraged, not refused: one nudge per session and ticket, and the next proposal passes.
        if matches!(spec.interpreter, Interpreter::Bash | Interpreter::Sh) {
            nudge_once(
                db,
                key,
                &who.name,
                slug,
                Nudge::ShellCondition,
                || {
                    format!(
                        "condition `{name}` is a shell script: write it in Python (`#!/usr/bin/env python3`, with `ovl_get`, `ovl_arg`, `ovl_since`) or TypeScript (`#!/usr/bin/env bun`, with `ovlGet`, `ovlArg`, `ovlSince`), which the reviewer reads more surely. To keep shell anyway, propose it again: this nudge comes once"
                    )
                },
                ctx.now,
            )?;
        }
        let params = ctx.args.strs("params").unwrap_or_default();
        check_param_names(params)?;
        blockers::put_probe(
            db,
            key,
            &NewProbe {
                name: &spec.name,
                title,
                description: &spec.description,
                script: &spec.script,
                params,
            },
            &who.name,
            ctx.now,
        )?;
        condition = lookup(db, key, name)?;
    } else if script.is_some() {
        let stored = condition
            .as_ref()
            .is_some_and(|c| c.script == script.unwrap_or(""));
        if !stored {
            return Err(Error::refused(format!(
                "condition `{name}` exists: use it by its name without `--script`, or propose yours under another name"
            )));
        }
    }
    let condition = condition
        .ok_or_else(|| Error::internal(format!("condition {name} vanished after it was stored")))?;
    if condition.review == Review::Rejected {
        return Err(Error::refused(format!(
            "condition `{name}` was rejected by the main session: {}. Fix the script and propose it under another name",
            condition
                .reasons
                .as_deref()
                .unwrap_or("no reasons recorded")
        )));
    }
    let args = parse_args(ctx.args.strs("arg").unwrap_or_default())?;
    check_params(&condition, &args)?;
    let first_ts = match ctx
        .args
        .str("first")
        .map(str::trim)
        .filter(|f| !f.is_empty())
    {
        None => ctx.now,
        Some(f) => parse_datetime(f)?.max(ctx.now),
    };
    Ok(Watch {
        condition,
        args,
        first_ts,
        every_s: parse_every(every)?,
    })
}

/// What a first run needs, gathered while the context is at hand: the run itself is awaited without it.
struct FirstRun {
    env: Env,
    key: String,
    token: String,
    timeout_s: u32,
    now: f64,
}

/// A token for the first run of a runnable condition; none for one still awaiting its review.
fn plan_first_run(ctx: &Ctx, watch: &Watch) -> Result<Option<FirstRun>, Error> {
    if !watch.condition.runnable() {
        return Ok(None);
    }
    let (db, key) = (ctx.db()?, ctx.key()?);
    let timeout_s = stored_int(db, key, PROBE_TIMEOUT_SETTING, PROBE_TIMEOUT_SECONDS)?;
    Ok(Some(FirstRun {
        env: ctx.env.clone(),
        key: key.to_owned(),
        token: issue_condition_token(db, key, ctx.now)?,
        timeout_s: u32::try_from(timeout_s.clamp(1, 600)).unwrap_or(60),
        now: ctx.now,
    }))
}

/// The first run: its answer decides whether the card is raised ([`park_refusal`]).
async fn run_first(plan: &FirstRun, watch: &Watch) -> ProbeRun {
    run_with_token(
        &plan.env,
        &plan.key,
        &plan.token,
        &watch.condition,
        &watch.args,
        plan.now,
        plan.timeout_s,
    )
    .await
}

/// Revoke the first run's token.
fn end_first_run(ctx: &Ctx, plan: &FirstRun) -> Result<(), Error> {
    revoke_token(ctx.db()?, &plan.token, ctx.now)
}

/// Refuse a card its first run says is pointless (already true, nothing to watch, can no longer hold, broken). A proposal
/// still pending is told to the main session by the idleness engine's next pass.
fn admit(watch: &Watch, run: Option<&ProbeRun>) -> Result<(), Error> {
    if let Some((_, why)) = run.and_then(park_refusal) {
        return Err(Error::refused(format!("condition {} {why}", watch.words())));
    }
    Ok(())
}

/// A `subject park` option that must be given.
fn require_park<'a>(ctx: &'a Ctx, what: &str) -> Result<&'a str, Error> {
    ctx.args
        .str(what)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::refused(format!("`subject park` needs `--{what}`")))
}

/// `subject park`, up to its condition: who owns it and what it watches. A session's hold must watch a condition;
/// only the user's may watch none, and then shows a Done button.
fn parked_watch(ctx: &Ctx, who: &Actor, slug: &str) -> Result<Option<Watch>, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let owner = require_park(ctx, "owner")?;
    let condition = require_park(ctx, "condition")?;
    if owner != "user" && find_session(db, owner, Some(key))?.is_none() {
        return Err(Error::refused(format!(
            "--owner `{owner}` is no session of this workspace: name the session that ends the wait, or `user`"
        )));
    }
    // A card is one per ticket: another owner or condition is another wait, and merging it into the open card would
    // drop the new owner.
    if let Some(open) = blockers::open_of(db, key, slug)?.into_iter().find(|c| {
        c.kind == BlockerKind::Parked && (c.owner.as_deref() != Some(owner) || c.prose != condition)
    }) {
        return Err(Error::refused(format!(
            "{slug} is already parked by B{} (owner {}, \"{}\"): end it with `--clear B{}` before parking it again",
            open.id,
            open.owner.as_deref().unwrap_or("nobody"),
            open.prose,
            open.id
        )));
    }
    match ctx
        .args
        .str("watch")
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        Some(name) => resolve_watch(ctx, who, slug, name, "5m").map(Some),
        None if owner == "user" => Ok(None),
        None => Err(Error::refused(format!(
            "a parked hold owned by {owner} needs `--watch <condition>` (with `--arg`): what that session does must be something Overlord can check, and a free-text condition is refused. The catalog has {}; `ticket-closed` fits \"{owner} must finish its ticket first\". Only a step the user takes, that no condition can see, parks without `--watch` (`--owner user`, shown with a Done button)",
            catalog_names()
        ))),
    }
}

/// Raise the parked card: named for its watch, or `parked` with a Done button when nothing can watch it.
fn parked_raise(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    watch: Option<&Watch>,
    run: Option<&ProbeRun>,
) -> Result<Output, Error> {
    if let Some(w) = watch {
        admit(w, run)?;
    }
    let (db, key) = (ctx.db()?, ctx.key()?);
    let owner = require_park(ctx, "owner")?;
    let condition = require_park(ctx, "condition")?;
    let name = watch.map_or_else(|| "parked".to_owned(), Watch::card_name);
    let target = watch.and_then(Watch::target);
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Parked,
            name: &name,
            target: target.as_deref(),
            prose: condition,
            detail: None,
            owner: Some(owner),
            raised_by: &who.name,
            next_ts: watch.and_then(Watch::next_ts),
            every_s: watch.map(|w| w.every_s),
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

/// `--case probe`, up to its condition.
fn probe_watch(ctx: &Ctx, who: &Actor, slug: &str) -> Result<Watch, Error> {
    let name = require(ctx, "name", "probe")?;
    resolve_watch(ctx, who, slug, name, "5m")
}

/// Raise the wait card of a condition.
fn probe_raise(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    watch: &Watch,
    run: Option<&ProbeRun>,
) -> Result<Output, Error> {
    admit(watch, run)?;
    let (db, key) = (ctx.db()?, ctx.key()?);
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: &watch.card_name(),
            target: watch.target().as_deref(),
            prose: &format!("Waits for {}", watch.words()),
            detail: None,
            owner: None,
            raised_by: &who.name,
            next_ts: watch.next_ts(),
            every_s: Some(watch.every_s),
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

fn named(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    name: &str,
    sha_known: &dyn Fn(&str) -> bool,
) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let case = Case::parse(name)?;
    if matches!(case, Case::Probe(_)) {
        return Err(Error::refused(
            "a condition wait is `--case probe` with `--name` (a catalog condition or your own) and `--arg`",
        ));
    }
    // A pull request URL is stored lowercase, as `task_links` records its repository: one pull request, one card.
    let target = check_target(&case, ctx.args.str("target"), ctx.now)?.map(|t| {
        if matches!(
            case,
            Case::PrChecksDone | Case::TrunkChecksDone | Case::OutsidePrMerged
        ) {
            t.to_lowercase()
        } else {
            t
        }
    });
    let target = check_case(db, key, slug, &case, target, sha_known)?;
    let next_ts = match (&case, target.as_deref()) {
        (Case::DatetimeReached, Some(t)) => Some(parse_datetime(t)?),
        (Case::Timeout, Some(t)) => Some(ctx.now + f64::from(parse_timeout(t)?)),
        (Case::WindowOpened, Some(t)) => parse_window(t)?.next(ctx.now).map(|(open, _)| open),
        _ => None,
    };
    if case.requires_next_ts() && next_ts.is_none() {
        return Err(Error::refused(format!(
            "{} cannot be scheduled (no next check time): pass a valid future target",
            case.slug()
        )));
    }
    debug_assert!(case.target_rule() != TargetRule::Required || target.is_some());
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: &case.name(),
            target: target.as_deref(),
            prose: &prose_of(&case, target.as_deref()),
            detail: None,
            owner: None,
            raised_by: &who.name,
            next_ts,
            every_s: None,
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

/// `subject block --case local-jobs-done`, before the agent is asked: the holder of `slug` and its pane.
fn local_jobs_holder(ctx: &Ctx, slug: &str) -> Result<(String, String), Error> {
    if ctx.args.str("target").is_some_and(|t| !t.trim().is_empty()) {
        return Err(Error::refused(
            "wait-local-jobs-done takes no --target: drop it, overlord reads your own sub-agents and jobs",
        ));
    }
    let (db, key) = (ctx.db()?, ctx.key()?);
    let holder = record_of(db, key, slug)?.session.ok_or_else(|| {
        Error::refused(format!(
            "{slug} has no session: no sub-agent or job of its runs"
        ))
    })?;
    let pane = find_session(db, &holder, Some(key))?
        .and_then(|a| a.pane)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| {
            Error::refused(format!(
                "{holder} has no running agent: no sub-agent or job of its runs"
            ))
        })?;
    Ok((holder, pane))
}

/// `subject block --case local-jobs-done`: the holder's own omp work (its sub-agents, its background jobs), as its
/// agent reported it (`jobs`), is what the card names; it keeps the pid of the child they run in (`target`), so a
/// relaunch reads as its jobs dying. Refused when nothing runs: there is nothing to wait on.
fn local_jobs_raise(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    holder: &str,
    jobs: &LocalJobs,
) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let LocalJobs::Live {
        pid,
        subagents,
        background,
    } = jobs
    else {
        return Err(Error::refused(format!(
            "{holder}'s omp child does not run: no sub-agent or job of its can be waited on"
        )));
    };
    if !jobs.pending() {
        return Err(Error::refused(format!(
            "nothing of {holder}'s runs now: omp lists no running sub-agent and no pending background job. The wait is over: take your next step, or declare what you wait on instead"
        )));
    }
    let target = pid.map(|p| p.to_string());
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: &Case::LocalJobsDone.name(),
            target: target.as_deref(),
            prose: &local_jobs::prose(subagents, *background),
            detail: Some(&local_jobs::detail(subagents, *background, ctx.now)),
            owner: None,
            raised_by: &who.name,
            next_ts: None,
            every_s: None,
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

async fn slack_reply_raise(ctx: Ctx, who: Actor) -> Result<Output, Error> {
    let (key, slug) = (ctx.key()?, ctx.required("slug")?);
    let generation = {
        let db = ctx.db()?;
        let generation = blockers::wait_generation(db, key, slug)?
            .ok_or_else(|| Error::refused("Slack reply waits require an open ticket assignment"))?;
        require_declarer(db, key, slug, &who)?;
        generation
    };
    let target = ctx.args.str("target").map_or_default(str::trim);
    let admission = crate::slack_reply::preflight(&ctx.env, key, target, ctx.now).await?;
    let (id, fresh) = admission.raise(ctx.db()?, slug, &who.name, &generation, ctx.clock.now())?;
    if fresh {
        let result = admission
            .history(ctx.clock.now())
            .await
            .and_then(|history| {
                admission.apply_history(ctx.db()?, id, &generation, history, ctx.clock.as_ref())
            });
        if result.is_err() {
            tracing::warn!(
                card_id = id,
                "Slack reply wait declaration catch-up was not recorded"
            );
        }
    }
    Ok(card(id, fresh))
}

/// `subject block`.
async fn block(mut ctx: Ctx) -> Result<Output, Error> {
    // Before the db is borrowed for the turn: the sha check awaits the app's token.
    let case_name = ctx.args.str("case").map_or("", str::trim);
    let app = if case_name == "overlord-live" {
        crate::github_app::daemon::DaemonGithub::shared(&ctx.env)
            .app_auth(overlord_core::version::RELEASE_REPO)
            .await?
    } else {
        None
    };
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let who = actor(db, key, ctx.args.str("session"), &ctx.caller())?;
    if let Some(id) = ctx.args.str("clear") {
        let (out, cleared) = clear(&ctx, &who, slug, id)?;
        match cleared {
            Some(ClearDelivery::Card(cleared)) if cleared.holder.is_some() => {
                let key = key.to_owned();
                cleared.tell(ctx.rpc()?, &key).await;
            }
            Some(ClearDelivery::Link(delivery)) => {
                let k = Keyed::of(&mut ctx)?;
                deliver_link(&mut ctx, &k, delivery).await?;
            }
            _ => {}
        }
        return Ok(out);
    }
    require_declarer(db, key, slug, &who)?;
    match case_name {
        "" => Err(Error::refused(format!(
            "`subject_block` needs `--case`: one of {} or `probe` (or `--clear B<id>`)",
            crate::idleness::cases::Case::BUILT_IN.join(", ")
        ))),
        "parked" | "park" if who.any_slug => Err(Error::refused(
            "parking is its own verb: `subject park` (`--owner`, `--condition`, `--watch`)",
        )),
        "parked" | "park" => Err(no_park_for(&who.name)),
        "probe" => {
            let watch = probe_watch(&ctx, &who, slug)?;
            let run = match plan_first_run(&ctx, &watch)? {
                Some(plan) => {
                    let run = run_first(&plan, &watch).await;
                    end_first_run(&ctx, &plan)?;
                    Some(run)
                }
                None => None,
            };
            probe_raise(&ctx, &who, slug, &watch, run.as_ref())
        }
        "local-jobs-done" => {
            let (holder, pane) = local_jobs_holder(&ctx, slug)?;
            let rpc = ctx.rpc()?;
            let jobs = local_jobs::read(rpc.as_ref(), &pane).await?;
            local_jobs_raise(&ctx, &who, slug, &holder, &jobs)
        }
        crate::slack_reply::CASE => slack_reply_raise(ctx, who).await,
        name => {
            let sha_known = |sha: &str| sha_in_overlord(ctx.exec.as_ref(), app.as_ref(), sha);
            named(&ctx, &who, slug, name, &sha_known)
        }
    }
}

/// Why a ticket session cannot park, and what it does instead.
fn no_park_for(name: &str) -> Error {
    Error::refused(format!(
        "{name} cannot park a ticket: only the main session and the user do. Wait on what you actually wait for: a built-in case ({}), a condition (`--case probe`), `subject_depend` on another ticket, or a `question` when only the user can act. When nothing can be watched, `--case timeout --target <10m to 60m>` wakes you to look again",
        Case::BUILT_IN.join(", ")
    ))
}

/// `subject park`: a parked card on `--slug`, the main session's or the user's alone. Overlordd's access class refuses
/// any other caller first; the verb refuses one again for a call that reaches it another way.
async fn park(ctx: Ctx) -> Result<Output, Error> {
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let who = actor(db, key, ctx.args.str("session"), &ctx.caller())?;
    if !who.any_slug {
        return Err(no_park_for(&who.name));
    }
    require_declarer(db, key, slug, &who)?;
    let watch = parked_watch(&ctx, &who, slug)?;
    let run = match watch
        .as_ref()
        .map(|w| plan_first_run(&ctx, w))
        .transpose()?
        .flatten()
    {
        Some(plan) => {
            let run = run_first(
                &plan,
                watch
                    .as_ref()
                    .ok_or_else(|| Error::internal("a first run without a watch"))?,
            )
            .await;
            end_first_run(&ctx, &plan)?;
            Some(run)
        }
        None => None,
    };
    parked_raise(&ctx, &who, slug, watch.as_ref(), run.as_ref())
}

const RULE_GATE: Gate = Gate {
    does: "records a refused call",
    instead: "this verb is the guard extension's; a refusal is recorded by it alone",
};

/// `subject block-rule`: the guard refused `call` by `rule`; the holder's session leaves an amber card.
async fn block_rule(mut ctx: Ctx) -> Result<Output, Error> {
    let text = ctx.inputs.stdin_text()?;
    let request: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("subject block-rule: stdin is no JSON: {e}")))?;
    let field = |name: &str| {
        request
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                Error::refused(format!(
                    "subject block-rule: stdin names no `{name}` string"
                ))
            })
    };
    let (rule, call, reason) = (field("rule")?, field("call")?, field("reason")?);
    let given = request
        .get("slug")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let now = ctx.clock.now();
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &RULE_GATE, &k.caller)?;
    let db = k.db();
    // Without a slug, the ticket the session holds; a session that holds none records nothing.
    let slug = match given {
        Some(slug) => slug,
        None => match open_of_session(&db, &k.key, &session)?.into_iter().next() {
            Some(t) => t.slug,
            None => return Ok(Output::Json(json!({ "id": null, "new": false }))),
        },
    };
    let who = Actor {
        any_slug: main_name(&db, &k.key)? == session,
        name: session,
        user: false,
    };
    require_declarer(&db, &k.key, &slug, &who)?;
    let first_line = reason.lines().next().unwrap_or("");
    let (id, fresh) = blockers::raise(
        &db,
        &k.key,
        &NewBlocker {
            slug: &slug,
            kind: BlockerKind::Rule,
            name: &rule,
            target: Some(&call),
            prose: &format!("Refused by rule {rule}"),
            detail: Some(&format!("{call}\n{first_line}")),
            owner: None,
            raised_by: &who.name,
            next_ts: None,
            every_s: None,
        },
        now,
    )?;
    Ok(Output::Json(
        json!({ "id": format!("B{id}"), "new": fresh }),
    ))
}

const CLEAR_RULE_GATE: Gate = Gate {
    does: "ends a session's refused-call cards",
    instead: "this verb is the guard extension's; the main session or the user clears a card with `subject block --clear B<id>`",
};

/// `subject clear-rule`: the calling session moved on past its refusals (a later call succeeded, or its turn ended),
/// so every open rule card it raised ends, on whichever ticket it raised it.
async fn clear_rule(mut ctx: Ctx) -> Result<Output, Error> {
    let now = ctx.clock.now();
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &CLEAR_RULE_GATE, &k.caller)?;
    let db = k.db();
    let mut cleared = Vec::new();
    for card in blockers::open_all(&db, &k.key)? {
        if card.kind == BlockerKind::Rule
            && card.raised_by == session
            && blockers::clear(&db, &k.key, card.id, &session, "moved-on", now)?
        {
            cleared.push(format!("B{}", card.id));
        }
    }
    Ok(Output::Json(json!({ "cleared": cleared })))
}

const BLOCKER_CLEAR_GATE: Gate = Gate {
    does: "clears any Blockers card",
    instead: "end a card of your own ticket with `subject_block --clear B<id>`, or message the main session which card is stale and why",
};

/// What `blocker clear` adds to its output when the entry it ended was the ticket's last hold and every pull request
/// link of the ticket merged: overlord closes the ticket once its session takes a turn and declares nothing.
fn last_hold_warning(told: bool) -> String {
    let tell = if told {
        "the session was told"
    } else {
        "no live session was told"
    };
    format!(
        "this was the ticket's last hold and every PR merged: overlord closes the ticket once its session takes a turn \
         and declares nothing; {tell}"
    )
}

enum ClearDelivery {
    Card(HandClear),
    Link(LinkDelivery),
}

/// `blocker clear`: the main session (or the user) ends any open card or task link of the workspace, recording who and
/// `cleared: <reason>`, then tells the live session holding its ticket, so it declares again if it still waits. When
/// the entry was a hold (a wait or parked card, a task link), `subjects.auto-close` is on and nothing holds the ticket
/// after it ([`nothing_holds`](crate::idleness::autoclose::nothing_holds): every PR merged, no other hold), the output
/// carries a `warning`: autoclose closes the ticket once its session took a turn with nothing declared.
async fn blocker_clear(mut ctx: Ctx) -> Result<Output, Error> {
    let now = ctx.clock.now();
    let id = card_id(ctx.required("id")?)?;
    let reason = ctx.required("reason")?.trim().to_owned();
    if reason.is_empty() {
        return Err(Error::refused(
            "`reason` says the session holding the card's ticket why it is stale: one sentence",
        ));
    }
    let k = Keyed::of(&mut ctx)?;
    let main = require_main_or_user(&k.db, &k.key, &BLOCKER_CLEAR_GATE, &k.caller)?;
    let (by, who, from) = match main.as_deref() {
        Some(name) => (name, Clearer::Session(name), name),
        None => ("user", Clearer::User, USER_SENDER),
    };
    let (entry, delivery) = {
        let db = k.db();
        let outcome = format!("cleared: {reason}");
        if let Some(row) = blockers::get(&db, &k.key, id)? {
            if let Some(cleared) = clear_managed_watch(
                &db,
                &k.key,
                &row,
                who,
                LinkClear {
                    by,
                    from,
                    outcome: Some(&outcome),
                    reason: Some(&reason),
                    delivery: link_dispatch(&ctx),
                    now,
                },
            )? {
                (cleared.entry, ClearDelivery::Link(cleared.delivery))
            } else {
                let hold = matches!(row.kind, BlockerKind::Wait | BlockerKind::Parked);
                let entry = clear_blocker(&db, &k.key, row, who, by, &outcome, now)?;
                let cleared = HandClear::read(
                    &db,
                    &k.key,
                    &HandClearOf {
                        slug: &entry.slug,
                        id: &entry.id,
                        prose: &entry.prose,
                        hold,
                    },
                    (by, from),
                    Some(&reason),
                    now,
                )?;
                (entry, ClearDelivery::Card(cleared))
            }
        } else {
            let cleared = clear_link_by_id(
                &db,
                &k.key,
                id,
                who,
                LinkClear {
                    by,
                    from,
                    outcome: Some(&outcome),
                    reason: Some(&reason),
                    delivery: link_dispatch(&ctx),
                    now,
                },
            )?;
            (cleared.entry, ClearDelivery::Link(cleared.delivery))
        }
    };
    let (told, last_hold) = match delivery {
        ClearDelivery::Card(cleared) => {
            let told = if cleared.holder.is_some() {
                cleared.tell(ctx.rpc()?, &k.key).await
            } else {
                None
            };
            (told, cleared.last_hold)
        }
        ClearDelivery::Link(delivery) => deliver_link(&mut ctx, &k, delivery).await?,
    };
    let warning = last_hold.then(|| last_hold_warning(told.is_some()));
    let mut out = serde_json::Map::new();
    out.insert("id".to_owned(), json!(entry.id));
    out.insert("cleared".to_owned(), json!(true));
    out.insert("slug".to_owned(), json!(entry.slug));
    out.insert("told".to_owned(), json!(told));
    if let Some(warning) = warning {
        out.insert("warning".to_owned(), json!(warning));
    }
    Ok(Output::Json(Value::Object(out)))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("blocker clear", Handler::async_fn(blocker_clear))?;
    registry.set("subject depend", Handler::async_fn(depend))?;
    registry.set("subject block", Handler::async_fn(block))?;
    registry.set("subject park", Handler::async_fn(park))?;
    registry.add_hidden(
        "subject block-rule",
        LeafKind::Keyed,
        "the guard extension's record of a refused call, an amber card on the session's ticket (stdin: {\"slug\": …, \"rule\": …, \"call\": …, \"reason\": …}; stdout: {\"id\": …, \"new\": …})",
        Vec::new(),
        Handler::async_fn(block_rule),
    )?;
    registry.add_hidden(
        "subject clear-rule",
        LeafKind::Keyed,
        "the guard extension's end of the calling session's refused-call cards, once a later call passed or its turn ended (stdout: {\"cleared\": [\"B<id>\", …]})",
        Vec::new(),
        Handler::async_fn(clear_rule),
    )
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    use crate::rpc::fake::{FakeHost, FakeRpc};
    use crate::store::blockers::{self, BlockerKind, NewBlocker};
    use crate::store::task_deps;
    use crate::tests::verb_support;
    use overlord_testkit::World;

    const KEY: &str = "/test/block";
    const PR: &str = "https://github.com/acme/app/pull/7";

    struct Suite {
        _host: verb_support::Hosted,
        world: World,
        /// The session host's fake: what it was told (`prompt <session> <text>` for a notice).
        rpc: Arc<Mutex<FakeRpc>>,
        /// The public API a condition's first run reads: a stand-in on a loopback port.
        api: String,
    }

    /// A loopback ticket-state reader. `after_read` can move the ticket after the observation but before the reply.
    fn fake_api(
        world: &World,
        after_read: impl Fn(&overlord_db::Db, &str) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let path_to_db = overlord_db::path_in(&world.state_dir());
        let env = world.env.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut raw = [0u8; 4096];
                let n = stream.read(&mut raw).unwrap_or(0);
                let head = String::from_utf8_lossy(&raw[..n]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("").to_owned();
                if let Some(auth) = head
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                {
                    log.lock().unwrap().push(auth.to_owned());
                }
                let route = path.split('?').next().unwrap_or("");
                let ticket = route.strip_prefix("/api/ticket-states/").and_then(|slug| {
                    let db = overlord_db::Db::open(&path_to_db, &env).unwrap();
                    let record = crate::store::tickets::record_of(&db, KEY, slug).ok()?;
                    after_read(&db, slug);
                    Some(serde_json::json!({
                        "slug": record.slug,
                        "open": record.is_open(),
                        "closed": record.closed_ts,
                        "session": record.session,
                    }))
                });
                let (status, body) = ticket.map_or_else(
                    || (404, r#"{"error":"no such thing"}"#.to_owned()),
                    |ticket| (200, ticket.to_string()),
                );
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (url, seen)
    }

    struct Ran {
        code: i32,
        out: String,
        err: String,
    }

    impl Ran {
        fn json(&self) -> Value {
            serde_json::from_str(&self.out)
                .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
        }
        fn error(&self) -> String {
            self.json()["error"].as_str().unwrap_or_default().to_owned()
        }
    }

    impl Suite {
        fn new() -> Suite {
            let world = World::new();
            let mut rpc = FakeRpc::new();
            for session in ["Ann", "Bob", "Q"] {
                rpc.child(session).pid = std::process::id();
            }
            let rpc = Arc::new(Mutex::new(rpc));
            let host =
                verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
            let api = fake_api(&world, |_, _| {}).0;
            let s = Suite {
                _host: host,
                world,
                rpc,
                api,
            };
            assert_eq!(
                s.run("", &["init", "--project", KEY, "--main", "Q"]).code,
                0
            );
            for name in ["Ann", "Bob"] {
                let r = s.run(
                    "",
                    &[
                        "session",
                        "add",
                        "--profile",
                        "worker",
                        "--project",
                        KEY,
                        "--name",
                        name,
                    ],
                );
                assert_eq!(r.code, 0, "{}{}", r.out, r.err);
            }
            for (slug, holder) in [
                ("ann-work", "Ann"),
                ("bob-work", "Bob"),
                ("loose", ""),
                ("open-t", ""),
                ("done-t", ""),
            ] {
                let mut args = vec!["subject", "add", "--project", KEY, "--slug", slug];
                if !holder.is_empty() {
                    args.extend(["--session", holder]);
                }
                assert_eq!(s.run("", &args).code, 0);
            }
            open_db(&s)
                .conn()
                .execute(
                    "UPDATE subjects SET closed_ts=1 WHERE workspace=?1 AND slug='done-t'",
                    [KEY],
                )
                .unwrap();
            s
        }

        fn run(&self, session: &str, args: &[&str]) -> Ran {
            let out = verb_support::Cli::new(&self.world)
                .args(args)
                .env("OVERLORD_SESSION", session)
                .env("OVERLORD_KEY", KEY)
                .env("OVERLORD_URL", &self.api)
                .run();
            Ran {
                code: out.code,
                out: out.stdout,
                err: out.stderr,
            }
        }

        fn verb(&self, session: &str, verb: &str, rest: &[&str]) -> Ran {
            let mut args = vec!["subject", verb, "--project", KEY];
            args.extend(rest);
            self.run(session, &args)
        }

        /// Turn `subjects.auto-close` on, as the main session's `config set` would.
        fn auto_close_on(&self) {
            let db = overlord_db::Db::open(
                &overlord_db::path_in(&self.world.state_dir()),
                &self.world.env,
            )
            .unwrap();
            crate::store::stored::store_value(
                &db,
                KEY,
                crate::config::stored::AUTO_CLOSE_SETTING,
                "on",
                0.0,
            )
            .unwrap();
        }

        fn link(&self, slug: &str, state: &str, pr: i64) {
            let db = overlord_db::Db::open(
                &overlord_db::path_in(&self.world.state_dir()),
                &self.world.env,
            )
            .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                     VALUES (?1, ?2, 'acme/app', ?3, ?4, 'branch', 0)",
                    rusqlite::params![KEY, slug, pr, state],
                )
                .unwrap();
        }
    }

    fn open_db(s: &Suite) -> overlord_db::Db {
        overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env).unwrap()
    }

    /// One open card of `kind` on `slug`, raised as each kind is in production.
    fn raw_card(s: &Suite, slug: &str, kind: BlockerKind, raised_by: &str) -> i64 {
        let owner = (kind == BlockerKind::Parked).then_some("user");
        blockers::raise(
            &open_db(s),
            KEY,
            &NewBlocker {
                slug,
                kind,
                name: kind.as_str(),
                target: None,
                prose: &format!("a {} card", kind.as_str()),
                detail: None,
                owner,
                raised_by,
                next_ts: None,
                every_s: None,
            },
            1.0,
        )
        .unwrap()
        .0
    }

    fn blocker_clear(s: &Suite, session: &str, id: &str, reason: &str) -> Ran {
        s.run(
            session,
            &[
                "blocker",
                "clear",
                "--project",
                KEY,
                "--id",
                id,
                "--reason",
                reason,
            ],
        )
    }

    fn notices_to(s: &Suite, session: &str) -> Vec<String> {
        let head = format!("prompt {session} ");
        s.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter_map(|c| c.strip_prefix(&head).map(str::to_owned))
            .collect()
    }

    #[test]
    fn a_managed_probe_clear_is_idempotent_only_through_subject_block() {
        let s = Suite::new();
        let db = open_db(&s);
        let id = blockers::raise(
            &db,
            KEY,
            &NewBlocker {
                slug: "ann-work",
                kind: BlockerKind::Wait,
                name: "probe:synthetic-result-reported",
                target: None,
                prose: "Wait for the synthetic result",
                detail: None,
                owner: None,
                raised_by: "Q",
                next_ts: None,
                every_s: None,
            },
            1.0,
        )
        .unwrap()
        .0;
        let id = format!("B{id}");
        let clear = || s.verb("Q", "block", &["--slug", "ann-work", "--clear", &id]);
        assert_eq!(clear().json()["cleared"], true);
        let duplicate = clear();
        assert_eq!(duplicate.code, 0, "{}{}", duplicate.out, duplicate.err);
        assert_eq!(duplicate.json()["cleared"], false);
        assert!(
            blocker_clear(&s, "Q", &id, "already ended")
                .error()
                .contains("already ended")
        );
        assert_eq!(notices_to(&s, "Ann").len(), 1);
    }

    #[test]
    fn the_main_session_clears_a_card_of_each_kind_and_records_itself_and_the_reason() {
        let s = Suite::new();
        for (kind, raised_by) in [
            (BlockerKind::Wait, "Ann"),
            (BlockerKind::Parked, "Ann"),
            (BlockerKind::Rule, "Ann"),
            (BlockerKind::BrokenInfra, "overlord"),
            (BlockerKind::BrokenAgent, "overlord"),
        ] {
            let id = raw_card(&s, "ann-work", kind, raised_by);
            let r = blocker_clear(&s, "Q", &format!("B{id}"), "the PR it waited on was closed");
            assert_eq!(r.code, 0, "{kind:?}: {}{}", r.out, r.err);
            assert_eq!(r.json()["id"], format!("B{id}"));
            assert_eq!(r.json()["told"], "Ann", "{kind:?}: the holder is live");
            let row = blockers::get(&open_db(&s), KEY, id).unwrap().unwrap();
            assert!(row.cleared_ts.is_some(), "{kind:?}");
            assert_eq!(
                (row.cleared_by.as_deref(), row.outcome.as_deref()),
                (Some("Q"), Some("cleared: the PR it waited on was closed")),
                "{kind:?}"
            );
        }
        let again = blocker_clear(&s, "Q", "B1", "stale");
        assert!(again.error().contains("already ended"), "{}", again.out);
    }

    fn wake_states(db: &overlord_db::Db, card_id: i64) -> Vec<String> {
        db.conn()
            .prepare("SELECT state FROM task_link_wakes WHERE card_id=?1")
            .unwrap()
            .query_map([card_id], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn the_main_session_clears_a_task_link_by_its_number() {
        let s = Suite::new();
        s.auto_close_on();
        s.link("ann-work", "merged", 7);
        let dep = task_deps::declare(
            &open_db(&s),
            KEY,
            "ann-work",
            "bob-work",
            "needs its api",
            "Ann",
            1.0,
        )
        .unwrap();
        let id = format!("B{}", dep.card_id);
        let worker = blocker_clear(&s, "Ann", &id, "not allowed");
        assert!(worker.error().contains("main session"), "{}", worker.out);
        let db = open_db(&s);
        assert_eq!(wake_states(&db, dep.card_id), Vec::<String>::new());
        let r = blocker_clear(&s, "Q", &id, "bob-work shipped its api already");
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let out = r.json();
        assert_eq!(out["told"], "Ann");
        assert!(out["warning"].as_str().unwrap().contains("last hold"));
        let row = task_deps::by_card(&db, KEY, dep.card_id).unwrap().unwrap();
        assert!(row.resolved_ts.is_some());
        assert_eq!(
            (row.resolved_by.as_deref(), row.outcome.as_deref()),
            (Some("Q"), Some("cleared: bob-work shipped its api already"))
        );
        assert_eq!(wake_states(&db, dep.card_id), ["accepted"]);
        let duplicate = blocker_clear(&s, "Q", &id, "already ended");
        assert!(
            duplicate.error().contains("has already ended"),
            "{}",
            duplicate.out
        );
        let reopened =
            task_deps::declare(&db, KEY, "ann-work", "bob-work", "another need", "Ann", 2.0)
                .unwrap();
        let stale = blocker_clear(&s, "Q", &id, "don't clear the next declaration");
        assert_ne!(stale.code, 0, "{}", stale.out);
        assert_eq!(
            task_deps::open_of(&db, KEY, "ann-work").unwrap(),
            [reopened]
        );
        let told = notices_to(&s, "Ann");
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains(&format!("{id} cleared by Q")));
        assert!(
            told[0].contains("Waits on bob-work: needs its api): bob-work shipped its api already")
        );
        assert!(told[0].contains("overlord closes your ticket"));
    }

    #[test]
    fn failing_to_record_a_link_wake_rolls_back_both_cli_clears() {
        let s = Suite::new();
        let db = open_db(&s);
        let dep =
            task_deps::declare(&db, KEY, "ann-work", "bob-work", "order", "Ann", 1.0).unwrap();
        db.conn()
            .execute_batch(
                "CREATE TRIGGER reject_link_wake BEFORE INSERT ON task_link_wakes
                 BEGIN SELECT RAISE(ABORT, 'link wake insert refused'); END;",
            )
            .unwrap();
        let moves = || -> i64 {
            db.conn()
                .query_row(
                    "SELECT count(*) FROM daemon_events WHERE event='blocker_moved'",
                    [],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let before = moves();
        let by_id = blocker_clear(&s, "Q", &format!("B{}", dep.card_id), "stale");
        let by_pair = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "bob-work", "--clear"],
        );
        for failed in [by_id, by_pair] {
            assert_ne!(failed.code, 0, "{}", failed.out);
            assert!(
                failed.err.contains("link wake insert refused"),
                "{}{}",
                failed.out,
                failed.err
            );
        }
        assert_eq!(
            task_deps::by_card(&db, KEY, dep.card_id).unwrap(),
            Some(dep)
        );
        assert_eq!(moves(), before, "neither failed clear moved a blocker");
        assert!(
            notices_to(&s, "Ann").is_empty(),
            "nothing committed to tell"
        );
    }

    #[test]
    fn both_local_cli_clears_queue_the_wake_before_reporting_no_host() {
        let s = Suite::new();
        let db = open_db(&s);
        let exact =
            task_deps::declare(&db, KEY, "ann-work", "bob-work", "api", "Ann", 1.0).unwrap();
        let pair = task_deps::declare(&db, KEY, "ann-work", "loose", "order", "Ann", 1.0).unwrap();
        let registry = crate::cli::registry(&s.world.env).unwrap();
        let id = format!("B{}", exact.card_id);
        let by_id = [
            "blocker",
            "clear",
            "--project",
            KEY,
            "--id",
            &id,
            "--reason",
            "released",
        ];
        let by_pair = [
            "subject",
            "depend",
            "--project",
            KEY,
            "--slug",
            "ann-work",
            "--on",
            "loose",
            "--clear",
        ];
        for (command, dep) in [(by_id.as_slice(), exact), (by_pair.as_slice(), pair)] {
            let argv: Vec<_> = command.iter().map(|&s| s.to_owned()).collect();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = registry.run(&argv, &s.world.env, &mut out, &mut err);
            let r = Ran {
                code,
                out: String::from_utf8(out).unwrap(),
                err: String::from_utf8(err).unwrap(),
            };
            assert!(r.error().contains("no session host"), "{}{}", r.out, r.err);
            assert_eq!(wake_states(&db, dep.card_id), ["pending"]);
            assert!(
                task_deps::by_card(&db, KEY, dep.card_id)
                    .unwrap()
                    .unwrap()
                    .resolved_ts
                    .is_some()
            );
        }
        assert_eq!(notices_to(&s, "Ann"), Vec::<String>::new());
    }

    #[test]
    fn a_worker_cannot_clear_a_card_with_blocker_clear_not_even_its_own() {
        let s = Suite::new();
        let theirs = raw_card(&s, "bob-work", BlockerKind::Wait, "Bob");
        let own = raw_card(&s, "ann-work", BlockerKind::Wait, "Ann");
        for id in [theirs, own] {
            let r = blocker_clear(&s, "Ann", &format!("B{id}"), "stale");
            assert_ne!(r.code, 0, "{}", r.out);
            assert!(r.error().contains("main session"), "{}", r.out);
            let row = blockers::get(&open_db(&s), KEY, id).unwrap().unwrap();
            assert!(row.cleared_ts.is_none(), "B{id} stays open");
        }
        assert_eq!(notices_to(&s, "Bob"), Vec::<String>::new());
    }

    #[test]
    fn the_live_holder_is_told_its_card_was_cleared_and_why() {
        let s = Suite::new();
        let id = raw_card(&s, "bob-work", BlockerKind::BrokenAgent, "overlord");
        let r = blocker_clear(
            &s,
            "Q",
            &format!("B{id}"),
            "Bob was relaunched and is working",
        );
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let told = notices_to(&s, "Bob");
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with(&format!("[bob-work] B{id} cleared by Q\nfrom Q")),
            "{}",
            told[0]
        );
        assert!(
            told[0].contains("Bob was relaunched and is working"),
            "{}",
            told[0]
        );
        assert!(told[0].contains("declare it again"), "{}", told[0]);
        assert_eq!(notices_to(&s, "Ann"), Vec::<String>::new());

        let loose = raw_card(&s, "loose", BlockerKind::Wait, "Q");
        let r = blocker_clear(&s, "Q", &format!("B{loose}"), "nobody waits");
        assert_eq!(
            r.json()["told"],
            Value::Null,
            "a ticket no session holds tells nobody"
        );
    }

    #[test]
    fn clearing_the_last_hold_of_a_ticket_whose_prs_all_merged_warns_and_tells_the_holder_it_may_close()
     {
        let s = Suite::new();
        s.auto_close_on();
        s.link("ann-work", "merged", 7);
        let id = raw_card(&s, "ann-work", BlockerKind::Wait, "Ann");
        let r = blocker_clear(&s, "Q", &format!("B{id}"), "the probe is stale");
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(r.json()["told"], "Ann");
        assert_eq!(r.json()["cleared"], true, "the existing fields stay");
        let warning = r.json()["warning"].as_str().unwrap_or_default().to_owned();
        assert!(warning.contains("last hold"), "{warning}");
        assert!(
            warning.contains("closes the ticket once its session takes a turn"),
            "{warning}"
        );
        assert!(warning.contains("the session was told"), "{warning}");
        let told = notices_to(&s, "Ann");
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with(&format!("[ann-work] B{id} cleared by Q")),
            "{}",
            told[0]
        );
        assert!(told[0].contains("the probe is stale"), "{}", told[0]);
        assert!(
            told[0].contains("overlord closes your ticket"),
            "{}",
            told[0]
        );
    }

    #[test]
    fn with_auto_close_off_clearing_the_last_hold_of_a_merged_ticket_warns_of_no_close() {
        let s = Suite::new();
        s.link("ann-work", "merged", 7);
        let id = raw_card(&s, "ann-work", BlockerKind::Wait, "Ann");
        let r = blocker_clear(&s, "Q", &format!("B{id}"), "the probe is stale");
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(r.json()["warning"], Value::Null, "overlord closes nothing");
        let told = notices_to(&s, "Ann");
        assert!(!told[0].contains("closes your ticket"), "{}", told[0]);
    }

    #[test]
    fn clearing_a_hold_while_another_holds_the_ticket_or_a_pr_is_open_warns_nothing() {
        let s = Suite::new();
        s.link("ann-work", "merged", 7);
        let first = raw_card(&s, "ann-work", BlockerKind::Wait, "Ann");
        let second = raw_card(&s, "ann-work", BlockerKind::Parked, "Ann");
        let r = blocker_clear(&s, "Q", &format!("B{first}"), "stale");
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(r.json()["warning"], Value::Null, "B{second} still holds it");
        let told = notices_to(&s, "Ann");
        assert!(!told[0].contains("closes your ticket"), "{}", told[0]);

        s.link("bob-work", "open", 8);
        let bob = raw_card(&s, "bob-work", BlockerKind::Wait, "Bob");
        let r = blocker_clear(&s, "Q", &format!("B{bob}"), "stale");
        assert_eq!(
            r.json()["warning"],
            Value::Null,
            "a pull request is still open"
        );
    }

    #[test]
    fn the_main_session_clearing_a_card_or_dropping_a_link_with_subject_verbs_tells_the_holder() {
        let s = Suite::new();
        let id = format!("B{}", raw_card(&s, "ann-work", BlockerKind::Wait, "Ann"));
        let r = s.verb("Q", "block", &["--slug", "ann-work", "--clear", &id]);
        assert_eq!(r.json()["cleared"], true, "{}{}", r.out, r.err);
        let made = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--reason", "order"],
        );
        let link = made.json()["dep"]["id"].as_str().unwrap().to_owned();
        let r = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--clear"],
        );
        assert_eq!(r.json()["resolved"], true, "{}{}", r.out, r.err);
        let told = notices_to(&s, "Ann");
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(
            told[0].starts_with(&format!("[ann-work] {id} cleared by Q")),
            "{}",
            told[0]
        );
        assert!(
            told[1].starts_with(&format!("[ann-work] {link} cleared by Q")),
            "{}",
            told[1]
        );

        let own = format!("B{}", raw_card(&s, "ann-work", BlockerKind::Wait, "Ann"));
        let r = s.verb("Ann", "block", &["--slug", "ann-work", "--clear", &own]);
        assert_eq!(r.json()["cleared"], true, "{}{}", r.out, r.err);
        assert_eq!(
            notices_to(&s, "Ann").len(),
            2,
            "the holder's own clear tells nobody"
        );
    }

    /// `name`'s agent runs in its pane (its name) with `subagents` sub-agents and, with `background`, a pending job.
    fn own_work(s: &Suite, name: &str, subagents: usize, background: bool) {
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        db.conn()
            .execute(
                "UPDATE sessions SET pane=?2 WHERE workspace=?1 AND name=?2",
                rusqlite::params![KEY, name],
            )
            .unwrap();
        let mut rpc = s.rpc.lock().unwrap();
        let child = rpc.child(name);
        child.pid = std::process::id();
        child.settled = Some(false);
        child.subagents = subagents;
        child.background = background;
    }

    #[test]
    fn a_local_jobs_wait_names_what_runs_and_is_refused_when_nothing_does() {
        let s = Suite::new();
        let args = ["--slug", "ann-work", "--case", "local-jobs-done"];
        own_work(&s, "Ann", 0, false);
        let idle = s.verb("Ann", "block", &args);
        assert!(
            idle.error().contains("nothing of Ann's runs now"),
            "{}{}",
            idle.out,
            idle.err
        );
        let targeted = s.verb("Ann", "block", &[&args[..], &["--target", "x"]].concat());
        assert!(
            targeted.error().contains("takes no --target"),
            "{}",
            targeted.out
        );
        own_work(&s, "Ann", 2, true);
        let r = s.verb("Ann", "block", &args);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let cards = stored_cards(&s, "ann-work");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "local-jobs-done");
        assert_eq!(
            cards[0].prose,
            "Waits for its 2 sub-agents and background jobs to settle"
        );
        let detail = cards[0].detail.clone().unwrap();
        assert!(
            detail.contains("sub-agent 0-Task (task, running"),
            "{detail}"
        );
        assert!(detail.contains("sub-agent 1-Task"), "{detail}");
        assert!(detail.contains("background jobs pending"), "{detail}");
        assert_eq!(cards[0].target, Some(std::process::id().to_string()));
    }

    fn stored_cards(s: &Suite, slug: &str) -> Vec<crate::store::blockers::BlockerRow> {
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        crate::store::blockers::open_of(&db, KEY, slug).unwrap()
    }

    #[test]
    fn a_holder_declares_a_link_and_another_worker_is_refused() {
        let s = Suite::new();
        let ok = s.verb(
            "Ann",
            "depend",
            &[
                "--slug",
                "ann-work",
                "--on",
                "bob-work",
                "--reason",
                "needs its api",
            ],
        );
        assert_eq!(ok.code, 0, "{}{}", ok.out, ok.err);
        assert_eq!(ok.json()["dep"]["on_slug"], "bob-work");
        let refused = s.verb(
            "Bob",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--reason", "x"],
        );
        assert!(refused.error().contains("held by Ann"), "{}", refused.out);
    }

    #[test]
    fn main_declares_for_another_ticket_and_alone_clears_a_link() {
        let s = Suite::new();
        let made = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--reason", "order"],
        );
        assert_eq!(made.code, 0, "{}{}", made.out, made.err);
        let worker = s.verb(
            "Ann",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--clear"],
        );
        assert!(
            worker.error().contains("only the main session"),
            "{}",
            worker.out
        );
        let impersonation = s.verb(
            "Ann",
            "depend",
            &[
                "--slug",
                "ann-work",
                "--on",
                "loose",
                "--session",
                "Q",
                "--clear",
            ],
        );
        assert!(
            impersonation
                .error()
                .contains("declares only for its own ticket")
        );
        let db = open_db(&s);
        let dep = task_deps::open_of(&db, KEY, "ann-work").unwrap().remove(0);
        assert_eq!(wake_states(&db, dep.card_id), Vec::<String>::new());

        let clear = || {
            s.verb(
                "Q",
                "depend",
                &["--slug", "ann-work", "--on", "loose", "--clear"],
            )
        };
        assert_eq!(clear().json(), serde_json::json!({ "resolved": true }));
        assert_eq!(clear().json(), serde_json::json!({ "resolved": false }));
        assert_eq!(wake_states(&db, dep.card_id), ["accepted"]);
        let ended = task_deps::by_card(&db, KEY, dep.card_id).unwrap().unwrap();
        assert_eq!(ended.resolved_by.as_deref(), Some("Q"));
        assert_eq!(ended.outcome, None);
        let told = notices_to(&s, "Ann");
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("(Waits on loose: order)\n\n"));
    }

    #[test]
    fn a_link_with_no_reason_is_refused() {
        let s = Suite::new();
        let r = s.verb("Ann", "depend", &["--slug", "ann-work", "--on", "bob-work"]);
        assert!(r.error().contains("--reason"), "{}", r.out);
    }

    #[test]
    fn a_pr_a_ticket_owns_is_a_link_not_an_outside_wait() {
        let s = Suite::new();
        s.link("bob-work", "open", 7);
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert!(
            r.error().contains("belongs to bob-work")
                && r.error().contains("subject_depend --on bob-work"),
            "{}",
            r.out
        );
        let free = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                "https://github.com/acme/app/pull/99",
            ],
        );
        assert_eq!(free.code, 0, "{}{}", free.out, free.err);
    }

    #[test]
    fn a_ticket_can_wait_for_its_own_ci_run() {
        let s = Suite::new();
        s.link("ann-work", "open", 5);
        let target = "https://github.com/acme/app/actions/runs/99";
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug", "ann-work", "--case", "run-done", "--target", target,
            ],
        );
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(
            stored_cards(&s, "ann-work")[0].target.as_deref(),
            Some(target)
        );
    }

    #[test]
    fn several_open_prs_and_no_target_list_them() {
        let s = Suite::new();
        s.link("ann-work", "open", 1);
        s.link("ann-work", "open", 2);
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        let e = r.error();
        assert!(
            e.contains("pull/1") && e.contains("pull/2") && e.contains("--target"),
            "{}",
            r.out
        );
        let one = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "pr-checks-done",
                "--target",
                "https://github.com/acme/app/pull/2",
            ],
        );
        assert_eq!(one.code, 0, "{}{}", one.out, one.err);
    }

    #[test]
    fn a_single_open_pr_is_the_default_target() {
        let s = Suite::new();
        s.link("ann-work", "open", 5);
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(r.json()["new"], true);
        let card = &stored_cards(&s, "ann-work")[0];
        assert_eq!(
            card.target.as_deref(),
            Some("https://github.com/acme/app/pull/5")
        );
        // The same pull request named by hand in another case is the same card.
        let again = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "pr-checks-done",
                "--target",
                "https://github.com/Acme/App/pull/5",
            ],
        );
        assert_eq!(again.json()["id"], r.json()["id"], "{}", again.out);
    }

    #[test]
    fn checks_with_no_target_and_no_open_pr_are_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        assert!(r.error().contains("no open pull request"), "{}", r.out);
    }

    #[test]
    fn a_tickets_own_pr_is_not_outside_and_a_closed_owners_pr_is() {
        let s = Suite::new();
        s.link("ann-work", "open", 7);
        let own = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert!(own.error().contains("ann-work's own"), "{}", own.out);
        let c = s.run(
            "Q",
            &["subject", "close", "--project", KEY, "--slug", "ann-work"],
        );
        assert_eq!(c.code, 0, "{}{}", c.out, c.err);
        let outside = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert_eq!(outside.code, 0, "{}{}", outside.out, outside.err);
    }

    #[test]
    fn a_second_parked_card_with_another_owner_is_refused_and_the_same_one_is_idempotent() {
        let s = Suite::new();
        let first = [
            "--slug",
            "ann-work",
            "--owner",
            "Bob",
            "--condition",
            "until open-t closes",
            "--watch",
            "ticket-closed",
            "--arg",
            "ticket=open-t",
        ];
        let a = s.verb("Q", "park", &first);
        let b = s.verb("Q", "park", &first);
        assert_eq!(a.code, 0, "{}{}", a.out, a.err);
        assert_eq!(a.json()["id"], b.json()["id"]);
        let other = s.verb(
            "Q",
            "park",
            &[
                "--slug",
                "ann-work",
                "--owner",
                "user",
                "--condition",
                "when Loup says",
            ],
        );
        assert!(
            other.error().contains("already parked by B"),
            "{}",
            other.out
        );
    }

    #[test]
    fn declaring_the_removed_session_turn_started_wait_is_refused_with_how_to_wait_instead() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "probe",
                "--name",
                "session-turn-started",
                "--arg",
                "session=Bob",
            ],
        );
        assert_ne!(r.code, 0, "{}{}", r.out, r.err);
        let err = r.error();
        assert!(err.contains("was removed"), "{err}");
        assert!(err.contains("end your turn"), "{err}");
    }

    #[test]
    fn an_unknown_node_is_refused() {
        let s = Suite::new();
        let node = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "node-online",
                "--target",
                "ghost",
            ],
        );
        assert!(
            node.error().contains("no node of that name"),
            "{}",
            node.out
        );
    }

    #[test]
    fn an_unknown_sha_for_overlord_live_is_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "overlord-live",
                "--target",
                "deadbeef00",
            ],
        );
        assert!(r.error().contains("no such commit"), "{}", r.out);
    }

    #[test]
    fn a_proposed_condition_waits_for_its_review_and_a_later_card_names_it_alone() {
        let s = Suite::new();
        let propose = [
            "--slug",
            "ann-work",
            "--case",
            "probe",
            "--name",
            "flag-is-live",
            "--title",
            "Flag live",
            "--description",
            "the flag is at 100%",
            "--script",
            "#!/usr/bin/env python3\nraise SystemExit(1)",
            "--every",
            "15m",
        ];
        let r = s.verb("Ann", "block", &propose);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let stored = crate::store::blockers::probe(&db, KEY, "flag-is-live")
            .unwrap()
            .unwrap();
        assert_eq!(stored.script, "#!/usr/bin/env python3\nraise SystemExit(1)");
        assert_eq!(stored.state, crate::store::blockers::ProbeState::Pending);
        let cards = crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "probe:flag-is-live");
        assert_eq!(cards[0].every_s, Some(900.0));
        assert_eq!(cards[0].next_ts, None, "a pending script is not run");
        let again = s.verb("Ann", "block", &propose);
        assert_eq!(again.json()["id"], r.json()["id"]);
        assert_eq!(again.json()["new"], false);
        let other_script = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "probe",
                "--name",
                "flag-is-live",
                "--script",
                "#!/usr/bin/env python3\nraise SystemExit(0)",
            ],
        );
        assert!(
            other_script.error().contains("exists"),
            "{}",
            other_script.out
        );
        assert!(
            crate::store::blockers::review_probe(&db, KEY, "flag-is-live", true, None, "Rex", 1.0)
                .unwrap()
        );
        let named_only = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "probe",
                "--name",
                "flag-is-live",
            ],
        );
        assert_eq!(named_only.code, 0, "{}{}", named_only.out, named_only.err);
        let bob = crate::store::blockers::open_of(&db, KEY, "bob-work").unwrap();
        assert!(
            bob[0].next_ts.is_some(),
            "an accepted condition is scheduled"
        );
        assert_eq!(bob[0].every_s, Some(300.0), "the default interval is 5m");
    }

    #[test]
    fn a_shell_proposal_is_nudged_once_toward_python_and_passes_when_the_proposer_keeps_shell() {
        let s = Suite::new();
        let propose = [
            "--slug",
            "ann-work",
            "--case",
            "probe",
            "--name",
            "flag-is-live",
            "--title",
            "Flag live",
            "--description",
            "the flag is at 100%",
            "--script",
            "#!/bin/sh\nexit 1",
        ];
        let nudged = s.verb("Ann", "block", &propose);
        assert!(nudged.error().contains("Python"), "{}", nudged.out);
        assert!(
            nudged.error().contains("propose it again"),
            "{}",
            nudged.out
        );
        let kept = s.verb("Ann", "block", &propose);
        assert_eq!(kept.code, 0, "{}{}", kept.out, kept.err);
    }

    #[test]
    fn a_timeout_lasts_from_ten_minutes_to_an_hour_and_is_due_when_it_elapses() {
        let s = Suite::new();
        let timeout = |slug: &str, delay: &str| {
            s.verb(
                "Ann",
                "block",
                &["--slug", slug, "--case", "timeout", "--target", delay],
            )
        };
        for delay in ["9m", "61m", "2h", "0m", "30", "30s"] {
            let refused = timeout("ann-work", delay);
            assert_ne!(refused.code, 0, "{delay}: {}", refused.out);
            assert!(
                refused.error().contains("from 10m to 60m"),
                "{delay}: {}",
                refused.error()
            );
        }
        let db = open_db(&s);
        assert!(
            blockers::open_of(&db, KEY, "ann-work").unwrap().is_empty(),
            "a refused timeout raises no card"
        );
        for (delay, stored, seconds) in [
            ("10m", "10m", 600.0),
            ("60m", "60m", 3600.0),
            ("1h", "60m", 3600.0),
        ] {
            let ok = timeout("ann-work", delay);
            assert_eq!(ok.code, 0, "{delay}: {}{}", ok.out, ok.err);
            let id: i64 = ok.json()["id"].as_str().unwrap()[1..].parse().unwrap();
            let row = blockers::get(&db, KEY, id).unwrap().unwrap();
            assert_eq!(
                (row.kind, row.name.as_str(), row.target.as_deref()),
                (BlockerKind::Wait, "timeout", Some(stored))
            );
            let due = row.next_ts.unwrap() - row.raised_ts;
            assert!((due - seconds).abs() < 1.0, "{delay}: due after {due}s");
            blockers::clear(&db, KEY, id, "Q", "cleared", row.raised_ts).unwrap();
        }
    }

    #[test]
    fn a_ticket_session_cannot_park_and_the_main_session_and_the_user_park_at_once() {
        let s = Suite::new();
        let on_user = [
            "--slug",
            "bob-work",
            "--owner",
            "user",
            "--condition",
            "Loup signs the form",
        ];
        let db = || {
            overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
                .unwrap()
        };
        // The verb itself: overlordd's access class refuses a ticket session.
        let forced = s.verb("Bob", "park", &on_user);
        assert_ne!(forced.code, 0, "{}{}", forced.out, forced.err);
        assert!(
            forced.error().contains("only Q"),
            "{}{}",
            forced.out,
            forced.err
        );
        // The old case of `subject block`: refused, pointing at a real wait or a timeout.
        for case in ["parked", "park"] {
            let old = s.verb("Bob", "block", &["--slug", "bob-work", "--case", case]);
            assert_ne!(old.code, 0, "{}{}", old.out, old.err);
            for words in ["cannot park", "--case timeout", "10m to 60m"] {
                assert!(
                    old.error().contains(words),
                    "names {words}: {}",
                    old.error()
                );
            }
        }
        assert!(
            crate::store::blockers::open_of(&db(), KEY, "bob-work")
                .unwrap()
                .is_empty(),
            "a refused park raises no card"
        );
        // The main session parks on the user at once: no nudge.
        let main = s.verb("Q", "park", &on_user);
        assert_eq!(main.code, 0, "{}{}", main.out, main.err);
        let cards = crate::store::blockers::open_of(&db(), KEY, "bob-work").unwrap();
        assert_eq!(
            (cards.len(), cards[0].kind, cards[0].owner.as_deref()),
            (1, BlockerKind::Parked, Some("user"))
        );
        // So does the user, on another ticket.
        let user = s.verb(
            "",
            "park",
            &[
                "--slug",
                "ann-work",
                "--owner",
                "user",
                "--condition",
                "Loup reads it",
            ],
        );
        assert_eq!(user.code, 0, "{}{}", user.out, user.err);
    }

    #[test]
    fn a_rejected_condition_is_refused_with_the_reviewers_reasons() {
        let s = Suite::new();
        let propose = [
            "--slug",
            "ann-work",
            "--case",
            "probe",
            "--name",
            "flag-is-live",
            "--title",
            "Flag live",
            "--description",
            "the flag is at 100%",
            "--script",
            "#!/usr/bin/env python3\nimport shutil\nshutil.rmtree('/tmp/x')\nraise SystemExit(1)",
        ];
        assert_eq!(s.verb("Ann", "block", &propose).code, 0);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        crate::store::blockers::review_probe(
            &db,
            KEY,
            "flag-is-live",
            false,
            Some("line 2 deletes files"),
            "Rex",
            1.0,
        )
        .unwrap();
        let again = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "probe",
                "--name",
                "flag-is-live",
            ],
        );
        assert!(
            again.error().contains("line 2 deletes files"),
            "{}",
            again.out
        );
    }

    #[test]
    fn catalog_conditions_refuse_what_already_holds_what_is_missing_and_wrong_arguments() {
        let s = Suite::new();
        let wait = |args: &[&str]| {
            let mut all = vec!["--slug", "ann-work", "--case", "probe"];
            all.extend(args);
            s.verb("Ann", "block", &all)
        };
        let ok = wait(&["--name", "ticket-closed", "--arg", "ticket=open-t"]);
        assert_eq!(ok.code, 0, "{}{}", ok.out, ok.err);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let card = &crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap()[0];
        assert_eq!(card.name, "probe:ticket-closed");
        assert_eq!(card.target.as_deref(), Some(r#"{"ticket":"open-t"}"#));
        assert!(card.next_ts.is_some());
        let holds = wait(&["--name", "ticket-closed", "--arg", "ticket=done-t"]);
        assert!(holds.error().contains("already holds"), "{}", holds.out);
        let missing = wait(&["--name", "ticket-closed", "--arg", "ticket=ghost"]);
        assert!(
            missing.error().contains("does not exist"),
            "{}",
            missing.out
        );
        let no_arg = wait(&["--name", "ticket-closed"]);
        assert!(no_arg.error().contains("--arg ticket"), "{}", no_arg.out);
        let extra = wait(&[
            "--name",
            "ticket-closed",
            "--arg",
            "ticket=open-t",
            "--arg",
            "x=1",
        ]);
        assert!(extra.error().contains("takes no `x`"), "{}", extra.out);
        let unknown = wait(&["--name", "no-such-thing-done"]);
        assert!(
            unknown.error().contains("The catalog has"),
            "{}",
            unknown.out
        );
        let script_on_catalog = wait(&[
            "--name",
            "ticket-closed",
            "--arg",
            "ticket=open-t",
            "--script",
            "#!/usr/bin/env python3\nraise SystemExit(1)",
        ]);
        assert!(
            script_on_catalog.error().contains("exists"),
            "{}",
            script_on_catalog.out
        );
        assert_eq!(
            crate::store::blockers::open_of(&db, KEY, "ann-work")
                .unwrap()
                .len(),
            1,
            "every refusal raised nothing"
        );
    }

    fn wait_on_ticket(s: &Suite, parked: bool, target: &str) -> Ran {
        let ticket = format!("ticket={target}");
        if parked {
            s.verb(
                "Q",
                "park",
                &[
                    "--slug",
                    "ann-work",
                    "--owner",
                    "user",
                    "--condition",
                    "pending close",
                    "--watch",
                    "ticket-closed",
                    "--arg",
                    &ticket,
                ],
            )
        } else {
            s.verb(
                "Ann",
                "block",
                &[
                    "--slug",
                    "ann-work",
                    "--case",
                    "probe",
                    "--name",
                    "ticket-closed",
                    "--arg",
                    &ticket,
                ],
            )
        }
    }

    #[test]
    fn neither_ticket_closed_verb_creates_a_hold_for_self_or_an_already_closed_target() {
        let s = Suite::new();
        let db = open_db(&s);
        crate::daemon::events::drain(&db).unwrap();
        for parked in [false, true] {
            let r = wait_on_ticket(&s, parked, "ann-work");
            assert!(r.error().contains("ann-work → ann-work"), "{}", r.out);
            let held = wait_on_ticket(&s, parked, "done-t");
            assert!(held.error().contains("already holds"), "{}", held.out);
        }
        assert_eq!(blockers::open_of(&db, KEY, "ann-work").unwrap(), []);
        assert!(
            crate::daemon::events::drain(&db)
                .unwrap()
                .into_iter()
                .all(|event| event != crate::daemon::events::DaemonEvent::BlockerMoved)
        );
    }

    #[test]
    fn neither_ticket_closed_verb_persists_a_hold_when_the_target_closes_after_the_read() {
        for parked in [false, true] {
            let mut s = Suite::new();
            s.api = fake_api(&s.world, |db, slug| {
                assert_eq!(slug, "open-t");
                db.conn()
                    .execute(
                        "UPDATE subjects SET closed_ts=1 WHERE workspace=?1 AND slug=?2",
                        rusqlite::params![KEY, slug],
                    )
                    .unwrap();
            })
            .0;
            let r = wait_on_ticket(&s, parked, "open-t");
            assert!(r.error().contains("open-t is closed"), "{}", r.out);
            let db = open_db(&s);
            assert_eq!(blockers::open_of(&db, KEY, "ann-work").unwrap(), []);
        }
    }

    #[test]
    fn the_first_run_reads_the_api_with_a_condition_token_that_is_revoked_after() {
        let mut s = Suite::new();
        let (url, seen) = fake_api(&s.world, |_, _| {});
        s.api = url;
        let ok = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "probe",
                "--name",
                "ticket-closed",
                "--arg",
                "ticket=open-t",
            ],
        );
        assert_eq!(ok.code, 0, "{}{}", ok.out, ok.err);
        let tokens = seen.lock().unwrap().clone();
        assert_eq!(tokens.len(), 1, "{tokens:?}");
        let token = tokens[0].rsplit(' ').next().unwrap().to_owned();
        assert!(token.starts_with("ovl_c_"), "{token}");
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        assert!(
            crate::store::tokens::token_owner(&db, &token)
                .unwrap()
                .is_none(),
            "the run's token is revoked once it ended"
        );
    }

    #[test]
    fn a_proposal_missing_its_fields_or_named_like_a_built_in_or_catalog_tool_is_refused() {
        let s = Suite::new();
        let propose = |name: &str, more: &[&str]| {
            let mut all = vec![
                "--slug",
                "ann-work",
                "--case",
                "probe",
                "--name",
                name,
                "--script",
                "#!/usr/bin/env python3\nraise SystemExit(1)",
                "--every",
                "15m",
            ];
            all.extend(more);
            s.verb("Ann", "block", &all)
        };
        assert!(propose("flag-is-live", &[]).error().contains("--title"));
        assert!(
            propose("flag-is-live", &["--title", "T"])
                .error()
                .contains("--description")
        );
        let built_in = propose("pr-checks-done", &["--title", "T", "--description", "d"]);
        assert!(built_in.error().contains("built-in"), "{}", built_in.out);
        let shaped = propose("flag", &["--title", "T", "--description", "d"]);
        assert!(shaped.error().contains("probe name"), "{}", shaped.out);
        let param = propose(
            "flag-is-live",
            &[
                "--title",
                "T",
                "--description",
                "d",
                "--params",
                "Bad Param",
            ],
        );
        assert!(param.error().contains("--params"), "{}", param.out);
    }

    #[test]
    fn a_parked_card_needs_an_owner_a_condition_and_a_watch_unless_the_user_owns_it() {
        let s = Suite::new();
        let bare = s.verb(
            "Q",
            "park",
            &["--slug", "ann-work", "--condition", "when Bob says"],
        );
        assert_ne!(bare.code, 0, "{}{}", bare.out, bare.err);
        assert!(bare.err.contains("--owner"), "{}{}", bare.out, bare.err);
        let no_owner_on_block = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "parked", "--owner", "Bob"],
        );
        assert!(
            no_owner_on_block.err.contains("--owner"),
            "a ticket session's verb has no park option: {}{}",
            no_owner_on_block.out,
            no_owner_on_block.err
        );
        let free_text = s.verb(
            "Q",
            "park",
            &[
                "--slug",
                "ann-work",
                "--owner",
                "Bob",
                "--condition",
                "when Bob says",
            ],
        );
        assert!(
            free_text.error().contains("free-text condition is refused"),
            "{}",
            free_text.out
        );
        let watched = s.verb(
            "Q",
            "park",
            &[
                "--slug",
                "ann-work",
                "--owner",
                "Bob",
                "--condition",
                "until open-t closes",
                "--watch",
                "ticket-closed",
                "--arg",
                "ticket=open-t",
            ],
        );
        assert_eq!(watched.code, 0, "{}{}", watched.out, watched.err);
        let ghost = s.verb(
            "Q",
            "park",
            &["--slug", "ann-work", "--owner", "Zed", "--condition", "c"],
        );
        assert!(ghost.error().contains("no session"), "{}", ghost.out);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let cards = crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap();
        assert_eq!(
            (cards[0].name.as_str(), cards[0].owner.as_deref()),
            ("probe:ticket-closed", Some("Bob"))
        );
        assert_eq!(cards[0].prose, "until open-t closes");
        let park_on_user = [
            "--slug",
            "bob-work",
            "--owner",
            "user",
            "--condition",
            "Loup signs the form",
        ];
        let user = s.verb("Q", "park", &park_on_user);
        assert_eq!(user.code, 0, "{}{}", user.out, user.err);
        let listed = crate::idleness::json::blockers_json(&db, KEY, 0.0).unwrap();
        let by_slug = |slug: &str| listed.iter().find(|b| b.slug == slug).unwrap();
        assert!(
            by_slug("bob-work").done_button,
            "nothing can watch the user's step"
        );
        assert!(
            !by_slug("ann-work").done_button,
            "a watched card clears itself"
        );
        assert_eq!(
            by_slug("ann-work").probe.as_ref().unwrap().review,
            "catalog"
        );
    }

    #[test]
    fn the_same_block_twice_is_one_card_and_another_worker_cannot_clear_it() {
        let s = Suite::new();
        let args = ["--slug", "ann-work", "--case", "pr-merged"];
        let first = s.verb("Ann", "block", &args);
        let second = s.verb("Ann", "block", &args);
        assert_eq!(first.json()["id"], second.json()["id"]);
        assert_eq!(second.json()["new"], false);
        let id = first.json()["id"].as_str().unwrap().to_owned();
        let other = s.verb("Bob", "block", &["--slug", "ann-work", "--clear", &id]);
        assert!(other.error().contains("cannot clear B"), "{}", other.out);
        let mine = s.verb("Ann", "block", &["--slug", "ann-work", "--clear", &id]);
        assert_eq!(mine.json()["cleared"], true, "{}", mine.out);
    }

    #[test]
    fn a_block_for_a_ticket_the_caller_does_not_hold_is_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Bob",
            "block",
            &["--slug", "ann-work", "--case", "pr-merged"],
        );
        assert!(r.error().contains("held by Ann"), "{}", r.out);
        let main = s.verb("Q", "block", &["--slug", "ann-work", "--case", "pr-merged"]);
        assert_eq!(main.code, 0, "{}{}", main.out, main.err);
    }

    #[test]
    fn block_rule_leaves_an_amber_card_on_the_held_ticket_and_none_without_one() {
        let s = Suite::new();
        let body = r#"{"rule":"gh-pr-merge","call":"gh pr merge 5","reason":"refused\nNo session merges"}"#;
        let out = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", "Ann")
            .env("OVERLORD_KEY", KEY)
            .stdin(body)
            .run();
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let cards = crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].kind, crate::store::blockers::BlockerKind::Rule);
        assert_eq!(cards[0].name, "gh-pr-merge");
        // A session holding nothing records nothing.
        s.run(
            "",
            &[
                "session",
                "add",
                "--profile",
                "worker",
                "--project",
                KEY,
                "--name",
                "Cy",
            ],
        );
        let none = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", "Cy")
            .env("OVERLORD_KEY", KEY)
            .stdin(body)
            .run();
        assert_eq!(none.code, 0, "{}{}", none.stdout, none.stderr);
        assert!(none.stdout.contains("null"), "{}", none.stdout);
    }

    fn block_rule_as(s: &Suite, session: &str, rule: &str) {
        let body = format!(r#"{{"rule":"{rule}","call":"x","reason":"refused"}}"#);
        let out = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", session)
            .env("OVERLORD_KEY", KEY)
            .stdin(&body)
            .run();
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    }

    #[test]
    fn clear_rule_ends_the_callers_rule_cards_and_leaves_its_waits_and_other_sessions_cards() {
        let s = Suite::new();
        block_rule_as(&s, "Ann", "opaque-script");
        block_rule_as(&s, "Ann", "gh-pr-merge");
        block_rule_as(&s, "Bob", "opaque-script");
        let wait = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-merged"],
        );
        assert_eq!(wait.code, 0, "{}{}", wait.out, wait.err);

        let r = s.verb("Ann", "clear-rule", &[]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(
            r.json()["cleared"].as_array().map(Vec::len),
            Some(2),
            "{}",
            r.out
        );

        let ann = stored_cards(&s, "ann-work");
        assert_eq!(ann.len(), 1, "{ann:?}");
        assert_eq!(ann[0].kind, crate::store::blockers::BlockerKind::Wait);
        let bob = stored_cards(&s, "bob-work");
        assert_eq!(bob.len(), 1, "{bob:?}");
        assert_eq!(bob[0].kind, crate::store::blockers::BlockerKind::Rule);

        let again = s.verb("Ann", "clear-rule", &[]);
        assert_eq!(
            again.json()["cleared"],
            serde_json::json!([]),
            "{}",
            again.out
        );
    }
}
