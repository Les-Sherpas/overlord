//! `overlord merge order|attach|update|review|cancel|status|plan|call|approve|allow-mass-deletion|extend|revoke|waive|train …`:
//! the merge slots a session orders as soon as it knows it will open a pull request. The owner reviews the exact
//! pushed head and records the result; overlordd marks the slot ready once the review, CI, and other gates pass. The
//! orchestrator alone calls them, extends a call and revokes one. A session cancels its own slot (or the main session
//! any); the orchestrator, the main session and the user revoke a call and waive a dependency. Nothing here merges: a
//! call starts overlord's land of the slot (`merge::land`, run by the slots pass), and no session ever merges. A head
//! whose tree deletes the repository is neither marked ready nor called
//! (`merge::mass_deletion`) unless the main session, on the user's word, or the user allowed its slot.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::conventional::{MergedPr, squash_message};
use overlord_core::exec::Exec;
use overlord_core::github::{PrState, origin_repo_of, repo_name, repo_of};
use overlord_core::json::js_trim;
use overlord_db::Db;
use serde_json::Value;

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Caller, Gate, require_main_or_user, require_session};
use crate::config::stored::{
    ADMIN_MERGE, FORCE_PUSH, PROTECTED_PUSH, TICKET_TTL_MAX, TICKET_TTL_MIN,
};
use crate::github_app::daemon::DaemonGithub;
use crate::locks::lock;
use crate::merge::attach::{
    AttachCtx, attach_pr, merge_auth, not_conventional, queue_lines, read_now, read_repo_now,
    squash_subject_required,
};
use crate::merge::ladder::{Stance, stance};
use crate::merge::mass_deletion;
use crate::merge::ready_gate::{CiOverride, gate_ready};
use crate::merge::slots::{
    Call, HoldEdit, NewOrder, NewSelfReview, Place, ReviewTool, Size, Slot, SlotState, Update,
    approve as approve_slot, call as call_slot, cancel as cancel_slot, extend as extend_slot,
    live_slots, message_orchestrator, minutes, plan, record_self_review, require_orchestrator,
    revoke as revoke_slot, slot_json, slot_line, slot_of_no, slot_of_pr, tell_orchestrator,
    tell_worker, ttl_minutes, waive as waive_dependency,
};
use crate::merge::train::{
    CarriageTarget, NewTrain, Train, TrainState, carried_prs, declare_train, drop_carried,
    end_train, ensure_train_of_slot, members_of_train, register_carried, set_carried_head,
    train_matching_slot, train_of_id, train_of_slot_no, train_slot, train_view,
};
use crate::merge::{admin_grants, push_grants};
use crate::notice::{Notice, RpcNotify, tell_main};
use crate::sha::short;
use crate::store::sessions::{main_name, orchestrator_name};
use crate::store::tickets::{ticket_id_of, ticket_session_of};
use crate::store::workspaces::assert_workspace;
use crate::vocab::{Say, TermId, vocabulary, word};

/// A notice or follow-up the verb does not wait on: its failure is logged under `what`, never the verb's answer.
fn best_effort<T>(what: &str, result: Result<T, Error>) {
    if let Err(e) = result {
        tracing::info!("{what}: {}", e.message());
    }
}

fn ticket_word(db: &Db, key: &str) -> Result<String, Error> {
    Ok(word(&vocabulary(db, key)?, TermId::Ticket, Say::ONE))
}

/// Refused unless `caller` is the work ticket's own session or the main session.
fn own_ticket(db: &Db, key: &str, caller: &str, slug: &str) -> Result<(), Error> {
    let main_session = main_name(db, key)?;
    if caller == main_session {
        return Ok(());
    }
    let session = ticket_session_of(db, key, slug)?;
    if session.as_deref() != Some(caller) {
        let label = ticket_id_of(db, key, slug)?.unwrap_or_else(|| slug.to_owned());
        let word = ticket_word(db, key)?;
        return Err(Error::refused(format!(
            "{word} {label} belongs to {}; only {main_session} or its session touches its merge slot",
            session.as_deref().unwrap_or("nobody")
        )));
    }
    Ok(())
}

fn ticket_slug(db: &Db, key: &str, id: Option<&str>, slug: Option<&str>) -> Result<String, Error> {
    if let Some(id) = id {
        return crate::store::tickets::ticket_slug_of(db, key, id);
    }
    if let Some(slug) = slug {
        return Ok(slug.to_owned());
    }
    Err(Error::refused(format!(
        "name the {}: --id <b64> (or --slug)",
        ticket_word(db, key)?
    )))
}

/// The slot a verb names: `--slot` (the order id the board shows).
fn named_slot(ctx: &Ctx) -> Result<i64, Error> {
    ctx.args
        .int("slot")
        .ok_or_else(|| Error::refused("name the slot: --slot <n> (its #n on `merge_status`)"))
}

/// The live slot a verb names, refused when it is terminal or unknown.
fn live_slot(db: &Db, key: &str, slot_no: i64) -> Result<Slot, Error> {
    match slot_of_no(db, key, slot_no)? {
        Some(s) if s.state.is_open() => Ok(s),
        Some(s) => Err(Error::refused(format!(
            "slot {} is {}: no live slot to change",
            s.label(),
            s.state.as_str()
        ))),
        None => Err(Error::refused(format!(
            "no slot #{slot_no} in this workspace"
        ))),
    }
}

/// The PR and slot revision that an in-flight GitHub read applies to.
fn same_slot_revision(before: &Slot, current: &Slot) -> bool {
    before.slot_no == current.slot_no
        && before.repo == current.repo
        && before.base == current.base
        && before.pr == current.pr
        && before.state == current.state
        && before.head_sha == current.head_sha
}

/// Refused unless `caller` is the slot's session or the main session.
fn own_slot(db: &Db, key: &str, caller: &str, s: &Slot) -> Result<(), Error> {
    let main_session = main_name(db, key)?;
    if caller == main_session || caller == s.session {
        return Ok(());
    }
    Err(Error::refused(format!(
        "slot {} belongs to {}; only {main_session} or its session changes it",
        s.label(),
        if s.session.is_empty() {
            "nobody"
        } else {
            &s.session
        }
    )))
}

/// `--repo`, else the GitHub `origin` of the caller's checkout: the client's, as it sent it, or this shell's.
async fn target_repo(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    key: &str,
    repo: Option<String>,
    inputs: &super::Inputs,
) -> Result<String, Error> {
    if let Some(repo) = repo {
        return Ok(repo);
    }
    let origin = if inputs.remote {
        inputs.origin.as_deref().and_then(repo_of)
    } else {
        let cwd = inputs.cwd()?;
        let exec = Arc::clone(exec);
        tokio::task::spawn_blocking(move || origin_repo_of(exec.as_ref(), &cwd))
            .await
            .map_err(Error::internal)?
    };
    let Some(origin) = origin else {
        return Err(Error::refused(
            "no --repo and this checkout names no GitHub remote",
        ));
    };
    assert_workspace(&lock(db), key)?;
    Ok(repo_name(&origin))
}

/// The `--ttl-minutes` a call or an extension lasts, else the workspace's `merge.ticket-ttl-minutes`.
fn ttl_of(db: &Db, key: &str, ctx: &Ctx) -> Result<i64, Error> {
    match ctx.args.int("ttl-minutes") {
        Some(m) if !(TICKET_TTL_MIN..=TICKET_TTL_MAX).contains(&m) => Err(Error::refused(format!(
            "--ttl-minutes takes {TICKET_TTL_MIN} to {TICKET_TTL_MAX}"
        ))),
        Some(m) => Ok(m),
        None => ttl_minutes(db, key),
    }
}

/// `--areas`: the path prefixes the session expects to touch.
fn areas_of(ctx: &Ctx) -> Option<Vec<String>> {
    ctx.args.strs("areas").map(|list| {
        list.iter()
            .map(|a| js_trim(a).trim_end_matches('/').to_owned())
            .filter(|a| !a.is_empty())
            .collect()
    })
}

/// `--depends`: the slots this one must land after. Blank entries are skipped, so `--depends=` (or an empty list from a
/// tool) names an empty list: the clear.
fn depends_of(ctx: &Ctx) -> Result<Option<Vec<i64>>, Error> {
    match ctx.args.strs("depends") {
        None => Ok(None),
        Some(list) => list
            .iter()
            .map(|n| js_trim(n))
            .filter(|n| !n.is_empty())
            .map(|n| {
                n.parse::<i64>().map_err(|_| {
                    Error::refused(format!("--depends takes a slot number, not {n:?}"))
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
    }
}

/// `--size`, one of `Size::ALL`; a value that is none of them is refused, never read as the default.
fn size_of(ctx: &Ctx) -> Result<Option<Size>, Error> {
    let Some(named) = ctx.args.str("size") else {
        return Ok(None);
    };
    let named = js_trim(named);
    Size::ALL
        .into_iter()
        .find(|z| z.as_str() == named)
        .map(Some)
        .ok_or_else(|| {
            let all: Vec<&str> = Size::ALL.iter().map(|z| z.as_str()).collect();
            Error::refused(format!("--size takes {}, not {named:?}", all.join(", ")))
        })
}

/// Whether the call names an edit at all: `--areas`, `--size`, `--eta-minutes`, `--depends` or `--note`.
fn names_edit(ctx: &Ctx) -> bool {
    ctx.args.strs("areas").is_some()
        || ctx.args.str("size").is_some()
        || ctx.args.int("eta-minutes").is_some()
        || ctx.args.strs("depends").is_some()
        || ctx.args.str("note").is_some()
}

/// An edit from `--areas`, `--size`, `--eta-minutes`, `--depends` and `--note`; none of them: refused, so a call with no
/// edit is never a silent no-op.
fn edits_of(slot: &Slot, ctx: &Ctx) -> Result<Update, Error> {
    let areas = areas_of(ctx);
    let depends = depends_of(ctx)?;
    let size = size_of(ctx)?;
    let eta = ctx.args.int("eta-minutes");
    let note = ctx.args.str("note").map(js_trim).map(str::to_owned);
    if areas.is_none() && depends.is_none() && size.is_none() && eta.is_none() && note.is_none() {
        return Err(Error::refused(format!(
            "name what changes on slot {}: --areas, --size, --eta-minutes, --depends or --note",
            slot.label()
        )));
    }
    Ok(Update {
        areas,
        depends,
        size,
        eta_minutes: eta,
        note,
        ..Update::default()
    })
}

async fn order(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let id = ctx.args.str("id").map(str::to_owned);
    let slug_arg = ctx.args.str("slug").map(str::to_owned);
    let repo_arg = ctx.args.str("repo").map(str::to_owned);
    let gate = Gate {
        does: "orders a merge slot",
        instead: "a merge slot is ordered by its work ticket's session, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let (slug, session) = {
        let db = k.db();
        assert_workspace(&db, &k.key)?;
        let slug = ticket_slug(&db, &k.key, id.as_deref(), slug_arg.as_deref())?;
        own_ticket(&db, &k.key, &caller, &slug)?;
        // The slot is its work ticket's session's: the main session orders on its behalf.
        let session = ticket_session_of(&db, &k.key, &slug)?.unwrap_or_else(|| caller.clone());
        (slug, session)
    };
    let named = target_repo(&k.db, &ctx.exec, &k.key, repo_arg, &ctx.inputs).await?;
    let github = DaemonGithub::shared(&ctx.env);
    merge_auth(&k.db, &ctx.exec, &github, &k.key, &named).await?;
    let facts = read_repo_now(&k.db, &ctx.exec, &github, &k.key, &named).await?;
    let base_arg = ctx.args.str("base").map(|b| js_trim(b).to_owned());
    let base = base_arg.unwrap_or_else(|| facts.default_branch.clone());
    let repo = facts.repo;
    let branch = match ctx.args.str("branch").map(js_trim) {
        Some("") => {
            return Err(Error::refused(
                "--branch names the head branch the slot's pull request will have, e.g. feat/my-task",
            ));
        }
        Some(named) => named.to_owned(),
        None => default_branch(&k.db, &ctx.exec, &k.key, &slug, &repo).await?,
    };
    let areas = areas_of(&ctx).unwrap_or_default();
    let depends = depends_of(&ctx)?.unwrap_or_default();
    let note = ctx.args.str("note").map(js_trim).map(str::to_owned);
    let slot = {
        let db = k.db();
        crate::merge::slots::order(
            &db,
            &k.key,
            &NewOrder {
                repo: &repo,
                repo_id: Some(facts.id),
                base: &base,
                default_base: &facts.default_branch,
                slug: &slug,
                session: &session,
                branch: &branch,
                areas: &areas,
                size: size_of(&ctx)?.unwrap_or(Size::Medium),
                eta_minutes: ctx.args.int("eta-minutes"),
                depends: &depends,
                note: note.as_deref(),
            },
            ctx.now,
        )?
    };
    let body = {
        let db = k.db();
        format!(
            "{session} ordered slot {label} for {repo} {base} ({size}{eta}{areas}), branch `{branch}`.\n\n- {line}\n\
             {queue}\n\nIts pull request attaches itself once it opens on that branch; it is called once its gate is \
             green.",
            label = slot.label(),
            size = slot.size.as_str(),
            eta = slot
                .eta_minutes
                .map_or_else(String::new, |m| format!(", ~{m}m")),
            areas = if slot.areas.is_empty() {
                String::new()
            } else {
                format!(", areas {}", slot.areas.join(", "))
            },
            line = slot_line(&db, &slot, ctx.now)?,
            queue = match queue_lines(&db, &slot, ctx.now)? {
                lines if lines.is_empty() => String::new(),
                lines => format!("\nThe other slots of its base:\n{}\n", lines.join("\n")),
            }
        )
    };
    best_effort(
        "merge order: orchestrator",
        tell_orchestrator(&k.db, &notify, &slot, Some(&session), &body).await,
    );
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

async fn attach(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let pr = ctx.required_int("pr")?;
    let gate = Gate {
        does: "attaches a pull request to a merge slot",
        instead: "a slot's pull request is attached by its work ticket's session, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let slot = {
        let db = k.db();
        assert_workspace(&db, &k.key)?;
        let slot = live_slot(&db, &k.key, slot_no)?;
        own_slot(&db, &k.key, &caller, &slot)?;
        slot
    };
    let github = DaemonGithub::shared(&ctx.env);
    let slot = attach_pr(
        &AttachCtx {
            db: &k.db,
            exec: &ctx.exec,
            github: &github,
            notify: &notify,
            key: &k.key,
            now: ctx.now,
        },
        &slot,
        pr,
        &slot.session,
    )
    .await?;
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// The head branch a slot's pull request will have when `merge order` names none: the branch the task's worktree is on
/// when that worktree is a checkout of `repo`, else the task's own `feat/<slug>`.
async fn default_branch(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    key: &str,
    slug: &str,
    repo: &str,
) -> Result<String, Error> {
    let worktree = crate::store::tickets::record_of(&lock(db), key, slug)?.worktree;
    let own = crate::swarm::worktree::subject_branch(slug);
    let Some(worktree) = worktree else {
        return Ok(own);
    };
    let exec = Arc::clone(exec);
    let repo = repo.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::swarm::pr_facts::branch_of(exec.as_ref(), &worktree)
            .filter(|(_, origin)| repo_name(origin).eq_ignore_ascii_case(&repo))
            .map_or(own, |(branch, _)| branch)
    })
    .await
    .map_err(Error::internal)
}

/// What `--hold` and `--reason` ask: hold the slot for a reason, release it, or neither. A hold names its reason; a
/// reason goes with `--hold=true` only.
fn hold_of(ctx: &Ctx) -> Result<Option<HoldEdit>, Error> {
    let reason = ctx.args.str("reason").map(js_trim);
    match (ctx.args.bool("hold"), reason) {
        (Some(true), Some(reason)) if !reason.is_empty() => {
            Ok(Some(HoldEdit::Hold(reason.to_owned())))
        }
        (Some(true), _) => Err(Error::refused(
            "--hold=true names why the slot is held with --reason, e.g. \"the release waits for #331\"",
        )),
        (Some(false), None) => Ok(Some(HoldEdit::Release)),
        (Some(false), Some(_)) => Err(Error::refused(
            "--reason goes with --hold=true: a release (--hold=false) names none",
        )),
        (None, Some(_)) => Err(Error::refused(
            "--reason goes with --hold=true: it names why the slot is held",
        )),
        (None, None) => Ok(None),
    }
}

async fn update(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let gate = Gate {
        does: "updates a merge slot",
        instead: "a slot is updated by its work ticket's session, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let ci_override = match ctx.args.str("ci-override").map(js_trim) {
        Some("") => {
            return Err(Error::refused(
                "--ci-override names why the slot is ready over its CI: a CI outage, a check this pull request cannot affect",
            ));
        }
        reason => reason.map(str::to_owned),
    };
    let given_head = ctx
        .args
        .str("head")
        .map(|h| js_trim(h).to_ascii_lowercase());
    let (mut edits, slot) = {
        let db = k.db();
        assert_workspace(&db, &k.key)?;
        let slot = live_slot(&db, &k.key, slot_no)?;
        own_slot(&db, &k.key, &caller, &slot)?;
        let mut edits = if names_edit(&ctx) {
            edits_of(&slot, &ctx)?
        } else {
            Update::default()
        };
        edits.ready = ctx.args.flag("ready");
        edits.hold = hold_of(&ctx)?;
        if ci_override.is_some() && !edits.ready {
            return Err(Error::refused(
                "--ci-override goes with --ready: it names why the slot is marked ready over its CI",
            ));
        }
        if matches!(edits.hold, Some(HoldEdit::Hold(_))) && edits.ready {
            return Err(Error::refused(
                "--hold=true and --ready contradict each other: a held slot is never ready",
            ));
        }
        if given_head.is_none() && !edits.ready && edits.hold.is_none() && !names_edit(&ctx) {
            return Err(Error::refused(format!(
                "name what changes on slot {}: --ready, --hold, --head, --areas, --size, --eta-minutes, --depends or \
                 --note",
                slot.label()
            )));
        }
        (edits, slot)
    };
    let github = DaemonGithub::shared(&ctx.env);
    if let Some(given) = given_head {
        let attached = slot.pr.map(|pr| (slot.repo.clone(), pr));
        edits.head = Some(full_head(&k.db, &ctx.exec, &github, &k.key, attached, &given).await?);
    }
    let passed = if edits.ready {
        let head = edits.head.as_deref().unwrap_or(&slot.head_sha);
        // A new commit will reset a ready or called slot before this request can promote it again.
        let already_ready = matches!(slot.state, SlotState::Ready | SlotState::Called);
        let moves_head = edits.moves_head(&slot);
        let preparing = (already_ready && moves_head).then(|| Slot {
            state: SlotState::Preparing,
            ..slot.clone()
        });
        let pass = gate_ready(
            &k.db,
            &ctx.exec,
            &github,
            &k.key,
            preparing.as_ref().unwrap_or(&slot),
            head,
            ci_override.as_deref(),
        )
        .await?;
        if let Some(pass) = &pass {
            if pass.head != head {
                return Err(Error::refused(format!(
                    "slot {}: GitHub's checks are on {}, not {}; refresh the slot's head, review the exact pushed \
                     head, and record it with `merge_review` before trying again",
                    slot.label(),
                    short(&pass.head),
                    short(head)
                )));
            }
        } else if slot.pr.is_some() && (!already_ready || moves_head) {
            return Err(Error::refused(format!(
                "slot {} cannot be marked ready without checking its head",
                slot.label()
            )));
        }
        pass
    } else {
        None
    };
    edits.no_ci = passed.as_ref().is_some_and(|p| p.no_ci);
    let bypassed = passed.and_then(|pass| pass.ci_override);
    edits.ci_override = bypassed
        .as_ref()
        .map(|o| (o.reason.clone(), o.covered.clone()));
    let slot = {
        let db = k.db();
        db.tx(|_| {
            let current = live_slot(&db, &k.key, slot_no)?;
            own_slot(&db, &k.key, &caller, &current)?;
            if edits.ready && !same_slot_revision(&slot, &current) {
                return Err(Error::refused(format!(
                    "slot {} changed while checking readiness; try again",
                    current.label()
                )));
            }
            crate::merge::slots::refresh(&db, &k.key, slot_no, &edits, ctx.now)
        })?
    };
    if let Some(CiOverride {
        reason, refusal, ..
    }) = &bypassed
    {
        let body = format!(
            "{caller} marked slot {} ready over its CI, reason: {reason}. The gate would have refused: {refusal}",
            slot.label()
        );
        best_effort(
            "merge update: ci override: orchestrator",
            tell_orchestrator(&k.db, &notify, &slot, Some(&caller), &body).await,
        );
        let is_main = main_name(&k.db(), &k.key).is_ok_and(|main| main == caller);
        if !is_main {
            let subject = format!("ci override: {}", slot.subject());
            let notice = Notice {
                tag: "merge",
                subject: &subject,
                from: &caller,
                body: &body,
            };
            best_effort(
                "merge update: ci override: main session",
                tell_main(&notify, &k.db, &k.key, &notice).await,
            );
        }
    }
    // What a new head changes is read as it is recorded, so a parallel call need not wait for the slots pass; the pass
    // reads it again if this fails.
    if edits.head.is_some()
        && let Some(pr) = slot.pr
        && let Err(e) = crate::merge::facts::ensure_head_facts(
            &k.db,
            &ctx.exec,
            &github,
            &k.key,
            &crate::merge::facts::HeadOf {
                repo: &slot.repo,
                pr,
                base: &slot.base,
                sha: &slot.head_sha,
            },
            ctx.now,
        )
        .await
    {
        tracing::info!("merge update: head facts: {}", e.message());
    }
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// Records the owner's `/review` or `ocr delegate` result for the slot's exact pushed head.
/// The slot's holder or the main session supplies the tool, the attached head as GitHub shows it now, the number
/// of findings still open on that head, and a summary. Readiness requires zero open findings on the current head.
async fn review(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let slot_no = named_slot(&ctx)?;
    let gate = Gate {
        does: "records a review of a merge slot's head",
        instead: "a slot's review is recorded by its work ticket's session, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let tool = ReviewTool::parse(js_trim(ctx.required("tool")?))?;
    let given = js_trim(ctx.required("head")?).to_ascii_lowercase();
    let findings = ctx.required_int("findings")?;
    let summary = ctx.required("summary")?.to_owned();
    let slot = {
        let db = k.db();
        assert_workspace(&db, &k.key)?;
        let slot = live_slot(&db, &k.key, slot_no)?;
        own_slot(&db, &k.key, &caller, &slot)?;
        slot
    };
    let github = DaemonGithub::shared(&ctx.env);
    let attached = slot.pr.map(|pr| (slot.repo.clone(), pr));
    let head = full_head(&k.db, &ctx.exec, &github, &k.key, attached, &given).await?;
    let db = k.db();
    let (slot, recorded_at) = db.atomically(|| -> Result<_, Error> {
        let current = live_slot(&db, &k.key, slot_no)?;
        own_slot(&db, &k.key, &caller, &current)?;
        if current.pr != slot.pr || current.repo != slot.repo {
            return Err(Error::refused(
                "the slot's pull request changed; read merge_status before recording a review",
            ));
        }
        let now = ctx.clock.now();
        record_self_review(
            &db,
            &k.key,
            &current,
            &NewSelfReview {
                sha: &head,
                tool,
                findings,
                summary: &summary,
                session: &caller,
            },
            now,
        )?;
        Ok((live_slot(&db, &k.key, slot_no)?, now))
    })?;
    let mut out = slot_json(&db, &slot, recorded_at)?;
    if findings == 0
        && slot.state == SlotState::Preparing
        && slot.hold.is_none()
        && crate::merge::ci::slot_ci(&db, &k.key, slot_no)?
            .is_some_and(|ci| ci.override_head.as_deref() == Some(slot.head_sha.as_str()))
        && let Some(fields) = out.as_object_mut()
    {
        fields.insert(
            "next_action".to_owned(),
            "If this head still needs a CI exception, mark the slot ready manually with `merge_update` \
             (`ready: true`, `ci_override` naming why). Overlord does not automatically reapply the previous override."
                .into(),
        );
    }
    Ok(Output::Json(out))
}

/// The full sha a session's `--head` names, read off the slot's pull request on GitHub: a short sha (`725db9c`) is
/// completed to it, a sha GitHub's head does not start with is refused (the push has not landed), and anything that is
/// no sha (`placeholder`) is refused. GitHub unreadable: only a full 40-hex sha passes. No pull request attached: the
/// value passes as given, for `slots::refresh` to refuse.
async fn full_head(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    attached: Option<(String, i64)>,
    given: &str,
) -> Result<String, Error> {
    if !crate::sha::is_sha_abbrev(given) {
        return Err(Error::refused(format!(
            "--head is the full 40-hex head the pull request now has (`git rev-parse HEAD` once your push landed), \
             not {given:?}"
        )));
    }
    let Some((repo, pr)) = attached else {
        return Ok(given.to_owned());
    };
    match read_now(db, exec, github, key, &repo, pr).await {
        Ok(view)
            if crate::sha::same_commit(given, &view.head) && crate::sha::is_sha40(&view.head) =>
        {
            Ok(view.head)
        }
        Ok(view) => Err(Error::refused(format!(
            "{repo}#{pr}'s head on GitHub is {:?}, not {given}: push first, then pass --head the sha \
             `git ls-remote origin refs/heads/<branch>` prints",
            view.head
        ))),
        Err(e) if crate::sha::is_sha40(given) => {
            tracing::info!("merge update: {repo}#{pr}: head read: {}", e.message());
            Ok(given.to_owned())
        }
        Err(e) => Err(Error::refused(format!(
            "--head {given} is a short sha and GitHub could not be read to complete it ({}): pass the full 40-hex \
             sha (`git rev-parse HEAD`)",
            e.message()
        ))),
    }
}

async fn cancel(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let note = ctx.args.str("note").map(js_trim).map(str::to_owned);
    let gate = Gate {
        does: "cancels a merge slot",
        instead: "a slot is cancelled by its work ticket's session, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let slot = {
        let db = k.db();
        let slot = live_slot(&db, &k.key, slot_no)?;
        own_slot(&db, &k.key, &caller, &slot)?;
        cancel_slot(&db, &k.key, slot_no, note.as_deref(), ctx.now)?
    };
    let body = format!("{caller} cancelled slot {}: nothing to call.", slot.label());
    best_effort(
        "merge cancel: orchestrator",
        tell_orchestrator(&k.db, &notify, &slot, Some(&caller), &body).await,
    );
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// A slot's place on the board: its state, the plan's position, and what it waits for.
fn place_of(p: &Place) -> Value {
    serde_json::json!({
        "slot": p.slot_no,
        "label": p.label,
        "repo": p.repo,
        "pr": p.pr,
        "base": p.base,
        "slug": p.slug,
        "session": p.session,
        "state": p.state,
        "areas": p.areas,
        "size": p.size,
        "eta_minutes": p.eta_minutes,
        "depends": p.depends,
        "position": p.position,
        "waiting": p.waiting,
    })
}

/// Whether `repo` passes `merge status --repo`: no filter, or the same name in any case.
fn matches_repo(filter: Option<&str>, repo: &str) -> bool {
    filter.is_none_or(|r| repo.eq_ignore_ascii_case(r))
}

/// A declared train's row under its base: what it carries, its driver, and whether that driver is gone.
fn declared_train_line(db: &Db, key: &str, t: &Train, now: f64) -> Result<String, Error> {
    let carries = crate::merge::train::carried_slots_of_train(db, key, t.id)?;
    let stale = if crate::merge::train::stale(db, key, t, now)? {
        " · its driver is gone: `merge_train_end` gives what it carries back"
    } else {
        ""
    };
    let carrying = if carries.is_empty() {
        "nothing yet".to_owned()
    } else {
        carries
            .iter()
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(format!(
        "  train {} assembling (id {}) · carrying {carrying} · driver {} · waits for its pull request{stale}",
        t.label(),
        t.id,
        t.driver
    ))
}

/// A plan place's row under its base: its slot's line once it has a pull request, else what it was ordered with.
fn place_line(db: &Db, key: &str, p: &Place, now: f64) -> Result<String, Error> {
    let state = if let Some(pr) = p.pr {
        match slot_of_pr(db, key, &p.repo, pr)? {
            Some(s) if s.slot_no == p.slot_no => slot_line(db, &s, now)?,
            _ => format!("{} {} · {}", p.label, p.state, p.waiting),
        }
    } else {
        let areas = if p.areas.is_empty() {
            String::new()
        } else {
            format!("areas {} · ", p.areas.join(", "))
        };
        format!(
            "{} {} (ordered) · {areas}{} · {}",
            p.label, p.repo, p.session, p.waiting
        )
    };
    let position = p.position.map_or_else(String::new, |n| format!("[{n}] "));
    Ok(format!("  {position}{state}"))
}

fn status(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    assert_workspace(db, key)?;
    let repo_filter = ctx.args.str("repo");
    let board = plan(db, key, ctx.now)?;
    let mut places: Vec<&Place> = board
        .places
        .iter()
        .filter(|p| matches_repo(repo_filter, &p.repo))
        .collect();
    // The live slots the plan leaves out (auto-merge no, a dependency unmet) are in `places` too: the plan reports them.
    places.sort_by(|a, b| {
        a.repo
            .cmp(&b.repo)
            .then(a.base.cmp(&b.base))
            .then_with(|| a.position.is_none().cmp(&b.position.is_none()))
            .then_with(|| a.position.cmp(&b.position))
            .then_with(|| a.slot_no.cmp(&b.slot_no))
    });
    if ctx.args.flag("json") {
        let all = live_slots(db, key)?
            .iter()
            .filter(|s| matches_repo(repo_filter, &s.repo))
            .map(|s| slot_json(db, s, ctx.now))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Output::Json(Value::Array(all)));
    }
    // A declared train has no slot of its own yet: it shows under its base as a row of its own.
    let declared: Vec<Train> = crate::merge::train::open_trains_of(db, key)?
        .into_iter()
        .filter(|t| t.train_pr.is_none())
        .filter(|t| matches_repo(repo_filter, &t.repo))
        .collect();
    let live = live_slots(db, key)?;
    let quota = crate::github_quota::status_lines(db, ctx.now)?;
    if live.is_empty() && declared.is_empty() {
        let mut out = quota;
        out.push("no merge slot is live".to_owned());
        return Ok(Output::Text(out.join("\n")));
    }
    let mut queues: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in &declared {
        queues
            .entry(format!("{}#{}", t.repo, t.base))
            .or_default()
            .push(declared_train_line(db, key, t, ctx.now)?);
    }
    for p in &places {
        queues
            .entry(format!("{}#{}", p.repo, p.base))
            .or_default()
            .push(place_line(db, key, p, ctx.now)?);
    }
    let mut out = quota;
    for (queue, lines) in queues {
        out.push(queue);
        out.extend(lines);
    }
    Ok(Output::Text(out.join("\n")))
}

fn plan_verb(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    assert_workspace(db, key)?;
    let board = plan(db, key, ctx.now)?;
    if ctx.args.flag("json") {
        let places: Vec<Value> = board.places.iter().map(place_of).collect();
        return Ok(Output::Json(serde_json::json!({
            "callable": board.callable,
            "places": places,
        })));
    }
    if board.places.is_empty() {
        return Ok(Output::Text("no merge slot is live".to_owned()));
    }
    // The text reads base by base: each base's turns, then its slots out of the order.
    let mut by_base: Vec<&Place> = board.places.iter().collect();
    by_base.sort_by(|a, b| {
        (a.repo.as_str(), a.base.as_str())
            .cmp(&(b.repo.as_str(), b.base.as_str()))
            .then_with(|| a.position.is_none().cmp(&b.position.is_none()))
            .then_with(|| a.position.cmp(&b.position))
            .then_with(|| a.slot_no.cmp(&b.slot_no))
    });
    let mut out = Vec::new();
    let mut current = String::new();
    for p in by_base {
        let own = format!("{}#{}", p.repo, p.base);
        if own != current {
            out.push(own.clone());
            current = own;
        }
        out.push(format!(
            "  {}{} {} {} · {} · {}",
            p.position.map_or_else(String::new, |n| format!("[{n}] ")),
            p.label,
            if p.pr.is_some() { "" } else { "(ordered)" },
            p.state,
            p.size,
            p.waiting
        ));
    }
    if !board.callable.is_empty() {
        out.push(String::new());
        out.push(format!(
            "call next: {}",
            board
                .callable
                .iter()
                .map(|n| format!("#{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(Output::Text(out.join("\n")))
}

/// The orchestrator alone: the caller's session, proven, whose profile is the orchestrator's.
fn require_orchestrator_caller(
    db: &Mutex<Db>,
    key: &str,
    caller: &Caller,
    does: &'static str,
) -> Result<String, Error> {
    let gate = Gate {
        does,
        instead: "order your slot with `merge order`, open your pull request, run `/review` or `ocr delegate` on \
                  its exact pushed head, and record the result with `merge_review`. Overlord marks the slot ready \
                  once the review has no open findings, CI is green and the other gates pass. Leave landing to \
                  the protected merge flow",
    };
    let session = require_session(db, key, &gate, caller)?;
    require_orchestrator(&lock(db), key, &session, does)?;
    Ok(session)
}

async fn call(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let slot_no = named_slot(&ctx)?;
    let caller = require_orchestrator_caller(&k.db, &k.key, &k.caller, "calls a merge slot")?;
    let (before, ttl, pr) = {
        let db = k.db();
        let s = live_slot(&db, &k.key, slot_no)?;
        let Some(pr) = s.pr else {
            return Err(Error::refused(format!(
                "slot {} holds no pull request yet: it is called once its pull request is attached and ready",
                s.label()
            )));
        };
        (s, ttl_of(&db, &k.key, &ctx)?, pr)
    };
    let repo = before.repo.clone();
    let github = DaemonGithub::shared(&ctx.env);
    let lane = crate::merge::ecluse::Lanes::default()
        .of(&k.db, &ctx.exec, &github, &k.key, &before)
        .await
        .map_err(|e| Error::refused(e.message().to_owned()))?;
    let by = match lane {
        crate::merge::ecluse::Lane::Label(_) => Some(format!(
            "`{}` on its default branch",
            crate::merge::ecluse::LANE_FILE
        )),
        crate::merge::ecluse::Lane::Land => None,
    };
    if let Some(by) = by {
        return Err(Error::refused(format!(
            "slot {} is in {repo}, which écluse lands ({by}): overlordd hands it to écluse once it is callable, and \
             nobody calls it",
            before.label()
        )));
    }
    merge_auth(&k.db, &ctx.exec, &github, &k.key, &repo).await?;
    let read = read_now(&k.db, &ctx.exec, &github, &k.key, &repo, pr).await?;
    if let Some(refusal) = mass_deletion::gate(
        &k.db,
        &ctx.exec,
        &github,
        &k.key,
        &before,
        Some(&read.head),
        "is not called",
    )
    .await?
    {
        return Err(Error::refused(refusal));
    }
    let method = read_repo_now(&k.db, &ctx.exec, &github, &k.key, &repo)
        .await?
        .method;
    // The squash message is checked now, before the call: a title or body that is no Conventional Commit goes back to
    // its session here, not at the land (which reads and checks it again before it merges).
    if squash_subject_required(&k.db(), &k.key, &repo, method)? {
        let carried_numbers = carried_prs(&k.db(), &k.key, &repo, pr)?;
        let mut views = Vec::with_capacity(carried_numbers.len());
        for c in carried_numbers {
            views.push((
                c,
                read_now(&k.db, &ctx.exec, &github, &k.key, &repo, c).await?,
            ));
        }
        let carried: Vec<MergedPr<'_>> = views.iter().map(|(c, v)| v.merged_as(*c)).collect();
        squash_message(&read.merged_as(pr), &carried).map_err(|e| {
            Error::refused(format!(
                "slot #{slot_no}: {}; its session does it, then the slot is called again",
                not_conventional(&repo, &e)
            ))
        })?;
    }
    let slot = call_slot(
        &k.db(),
        &k.key,
        &Call {
            slot_no,
            caller: &caller,
            current_head: &read.head,
            depends: read.depends,
            ttl_minutes: ttl,
        },
        ctx.now,
    )?;
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// Who revokes a call or waives a dependency: the user (no session: `None`) passes; a session must be the main session or
/// the orchestrator. `true` when it is the orchestrator.
fn require_revoker(
    k: &Keyed,
    does: &'static str,
    orchestrator_does: &str,
) -> Result<(Option<String>, bool), Error> {
    if k.caller.claimed_session().is_none() {
        assert_workspace(&k.db(), &k.key)?;
        return Ok((None, false));
    }
    let gate = Gate {
        does,
        instead: "message the orchestrator about the slot",
    };
    let session = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let db = k.db();
    let main = session == main_name(&db, &k.key)?;
    if !main {
        require_orchestrator(&db, &k.key, &session, orchestrator_does)?;
    }
    Ok((Some(session), !main))
}

async fn revoke(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let reason = js_trim(ctx.required("reason")?).to_owned();
    if reason.is_empty() {
        return Err(Error::refused("--reason says its session why"));
    }
    let (revoker, by_orchestrator) = require_revoker(
        &k,
        "revokes a merge slot's call",
        "revokes a call, beside the main session and the user",
    )?;
    let (slot, orchestrator) = {
        let db = k.db();
        let slot = revoke_slot(&db, &k.key, slot_no, &reason, ctx.now)?;
        (slot, orchestrator_name(&db, &k.key)?)
    };
    let by = revoker.as_deref().unwrap_or("the user");
    let body = format!(
        "slot {}'s call is revoked by {by}: {reason}\n\nOverlord no longer lands it. Run `merge_status`, then {} \
         before you mark it ready again (`merge_update` with `ready: true`).",
        slot.label(),
        message_orchestrator(orchestrator.as_deref())
    );
    best_effort(
        "merge revoke: session",
        tell_worker(&k.db, &notify, &slot, revoker.as_deref(), &body).await,
    );
    if !by_orchestrator
        && let Err(e) = tell_orchestrator(&k.db, &notify, &slot, revoker.as_deref(), &body).await
    {
        tracing::info!("merge revoke: orchestrator: {}", e.message());
    }
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// `merge approve`: the main session, on the user's word, or the user approves the call of a ready slot under
/// `merge.auto-merge: ask` (or `deploys-ask` on a repository that deploys). The orchestrator is told it may call it.
async fn approve(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let gate = Gate {
        does: "approves a merge slot's call",
        instead: "the user answers the question the orchestrator relays; the main session runs the approval on their word",
    };
    let by = require_main_or_user(&k.db, &k.key, &gate, &k.caller)?;
    assert_workspace(&k.db(), &k.key)?;
    let slot = approve_slot(&k.db(), &k.key, slot_no, ctx.now)?;
    let who = by.as_deref().unwrap_or("the user");
    let body = format!(
        "{who} approved slot {} ({}) for a call on {}: call it now (`merge_call` with `slot`: {}).",
        slot.label(),
        slot.name(),
        short(&slot.head_sha),
        slot.slot_no
    );
    best_effort(
        "merge approve: orchestrator",
        tell_orchestrator(&k.db, &notify, &slot, by.as_deref(), &body).await,
    );
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// `merge allow-mass-deletion`: the main session, on the user's word, or the user lets a slot land a head whose tree
/// deletes the repository, or most of it (`merge::mass_deletion`). Logged on the slot and its ticket, told to its
/// session and the orchestrator.
async fn allow_mass_deletion(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let reason = js_trim(ctx.required("reason")?).to_owned();
    if reason.is_empty() {
        return Err(Error::refused(
            "--reason says what the user said: why this pull request deletes most of the repository",
        ));
    }
    let gate = Gate {
        does: "allows a merge slot a mass deletion",
        instead: "a mass deletion lands on the user's word: message the main session, which allows the slot once the user said so",
    };
    let by = require_main_or_user(&k.db, &k.key, &gate, &k.caller)?;
    let who = by.as_deref().unwrap_or("the user");
    let slot = mass_deletion::allow(&k.db(), &k.key, slot_no, who, &reason, ctx.now)?;
    let body = format!(
        "{who} allowed slot {} ({}) to land a mass deletion, on the user's word: {reason}. A head whose tree deletes most \
         of the repository is no longer refused at ready, call or merge.",
        slot.label(),
        slot.name()
    );
    best_effort(
        "merge allow-mass-deletion: session",
        tell_worker(&k.db, &notify, &slot, by.as_deref(), &body).await,
    );
    best_effort(
        "merge allow-mass-deletion: orchestrator",
        tell_orchestrator(&k.db, &notify, &slot, by.as_deref(), &body).await,
    );
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// `merge waive`: the escape hatch for a plan that cannot move (a dependency cycle, a holder that stalled, a
/// dependency its session set by mistake). The waived dependency and the reason go in the slot's history and to its
/// session.
async fn waive(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let reason = js_trim(ctx.required("reason")?).to_owned();
    if reason.is_empty() {
        return Err(Error::refused("--reason says why the slot may land first"));
    }
    let dependency = ctx.args.int("dependency");
    let (waiver, by_orchestrator) = require_revoker(
        &k,
        "waives a merge slot's dependency",
        "waives a dependency, beside the main session and the user",
    )?;
    let (slot, dropped) = waive_dependency(&k.db(), &k.key, slot_no, dependency, &reason, ctx.now)?;
    let by = waiver.as_deref().unwrap_or("the user");
    let list = dropped
        .iter()
        .map(|d| format!("#{d}"))
        .collect::<Vec<_>>()
        .join(", ");
    let body = format!(
        "{by} waived slot {}'s dependency on {list}: {reason}\n\nThe slot no longer waits for it; `merge plan` shows \
         where it stands.",
        slot.label()
    );
    best_effort(
        "merge waive: session",
        tell_worker(&k.db, &notify, &slot, waiver.as_deref(), &body).await,
    );
    if !by_orchestrator
        && let Err(e) = tell_orchestrator(&k.db, &notify, &slot, waiver.as_deref(), &body).await
    {
        tracing::info!("merge waive: orchestrator: {}", e.message());
    }
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    let Value::Object(mut fields) = out else {
        return Err(Error::internal(format!(
            "slot {}: the slot JSON is no object",
            slot.label()
        )));
    };
    fields.insert("waived".to_owned(), serde_json::json!(dropped));
    Ok(Output::Json(Value::Object(fields)))
}

async fn extend(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let slot_no = named_slot(&ctx)?;
    let caller =
        require_orchestrator_caller(&k.db, &k.key, &k.caller, "extends a merge slot's call")?;
    let slot = {
        let db = k.db();
        let ttl = ttl_of(&db, &k.key, &ctx)?;
        extend_slot(&db, &k.key, slot_no, ttl, ctx.now)?
    };
    let left = slot.expires_ts.map_or(0, |e| minutes(e - ctx.now));
    let body = format!("slot {}'s call now runs {left} more minutes.", slot.label());
    best_effort(
        "merge extend: session",
        tell_worker(&k.db, &notify, &slot, Some(&caller), &body).await,
    );
    let out = slot_json(&k.db(), &slot, ctx.now)?;
    Ok(Output::Json(out))
}

/// The train a verb names: its own slot, or a train by its declaration id.
#[derive(Clone, Copy)]
enum TrainName {
    Slot(i64),
    Id(i64),
}

impl TrainName {
    fn of(ctx: &Ctx) -> Result<Self, Error> {
        if let Some(slot_no) = ctx.args.int("slot") {
            Ok(Self::Slot(slot_no))
        } else if let Some(id) = ctx.args.int("id") {
            Ok(Self::Id(id))
        } else {
            Err(Error::refused(
                "name the train: --slot <n> (the train's own slot), or a declared train's --id",
            ))
        }
    }

    fn recorded(self, db: &Db, key: &str, caller: &str) -> Result<(Train, bool), Error> {
        let train = match self {
            Self::Slot(slot_no) => match train_of_slot_no(db, key, slot_no)? {
                Some(t) => t,
                None => return Err(not_a_train(&train_slot_named(db, key, slot_no)?)),
            },
            Self::Id(id) => train_of_id(db, key, id)?
                .ok_or_else(|| Error::refused(format!("no merge train {id}")))?,
        };
        let own = authorize_recorded_train(db, key, caller, &train)?;
        Ok((train, own))
    }

    fn for_add(self, db: &Db, key: &str, caller: &str) -> Result<(AddTrain, bool), Error> {
        let Self::Slot(slot_no) = self else {
            let (train, own) = self.recorded(db, key, caller)?;
            return Ok((AddTrain::Recorded(train), own));
        };
        let slot = train_slot_named(db, key, slot_no)?;
        if let Some(train) = train_matching_slot(db, key, &slot)? {
            if train.slot_no == Some(slot_no) {
                let own = authorize_recorded_train(db, key, caller, &train)?;
                return Ok((AddTrain::Recorded(train), own));
            }
            if slot.pr.is_none() || !slot.state.is_open() {
                return Err(not_a_train(&slot));
            }
            // A reattached PR keeps its existing train's driver, not the new slot's holder.
            refuse_closed_train(&train, train.state == TrainState::Ended)?;
            let own = authorize_train(db, key, caller, &train.driver, || train.name())?;
            return Ok((AddTrain::Repoint(train, slot_no), own));
        }
        if slot.pr.is_none() || !slot.state.is_open() {
            return Err(not_a_train(&slot));
        }
        let own = authorize_train(db, key, caller, &slot.session, || slot.name())?;
        Ok((AddTrain::First(slot), own))
    }

    fn reread(
        self,
        db: &Db,
        key: &str,
        caller: &str,
        before: &Train,
    ) -> Result<(Train, bool), Error> {
        let (train, own) = self.recorded(db, key, caller)?;
        if train != *before {
            return Err(train_changed(&before.name()));
        }
        Ok((train, own))
    }
}

fn train_slot_named(db: &Db, key: &str, slot_no: i64) -> Result<Slot, Error> {
    slot_of_no(db, key, slot_no)?
        .ok_or_else(|| Error::refused(format!("no slot #{slot_no} in this workspace")))
}

fn not_a_train(slot: &Slot) -> Error {
    Error::refused(format!(
        "slot {} carries nothing: it is no merge train",
        slot.label()
    ))
}

fn train_changed(name: &str) -> Error {
    Error::refused(format!("{name} changed while reading GitHub; try again"))
}

fn refuse_closed_train(train: &Train, reopening: bool) -> Result<(), Error> {
    if !train.state.is_open() && !reopening {
        return Err(Error::refused(format!(
            "{} is {}: only a declared or live train is changed",
            train.name(),
            train.state.as_str()
        )));
    }
    Ok(())
}

fn authorize_recorded_train(
    db: &Db,
    key: &str,
    caller: &str,
    train: &Train,
) -> Result<bool, Error> {
    refuse_closed_train(train, false)?;
    authorize_train(db, key, caller, &train.driver, || train.name())
}

fn authorize_train(
    db: &Db,
    key: &str,
    caller: &str,
    driver: &str,
    name: impl FnOnce() -> String,
) -> Result<bool, Error> {
    let own = driver == caller;
    if !own
        && orchestrator_name(db, key)?.as_deref() != Some(caller)
        && caller != main_name(db, key)?
    {
        return Err(Error::refused(format!(
            "{} is changed by its own session ({driver}), the orchestrator or the main session, not {caller}",
            name()
        )));
    }
    Ok(own)
}

/// An add can name a train by its slot before the train row exists (or before that PR's train follows the slot).
enum AddTrain {
    Recorded(Train),
    First(Slot),
    Repoint(Train, i64),
}

impl AddTrain {
    fn pull_request(&self) -> (&str, Option<i64>) {
        match self {
            Self::Recorded(t) | Self::Repoint(t, _) => (&t.repo, t.train_pr),
            Self::First(s) => (&s.repo, s.pr),
        }
    }

    fn own_slot_no(&self) -> Option<i64> {
        match self {
            Self::Recorded(t) => t.slot_no,
            Self::First(s) => Some(s.slot_no),
            Self::Repoint(_, n) => Some(*n),
        }
    }

    fn carriage_target(&self) -> CarriageTarget<'_> {
        match self {
            Self::Recorded(t) => CarriageTarget::Recorded(t, None),
            Self::Repoint(t, slot_no) => CarriageTarget::Recorded(t, Some(*slot_no)),
            Self::First(s) => CarriageTarget::Prospective(s),
        }
    }

    fn matches(&self, before: &Self) -> bool {
        match (self, before) {
            (Self::Recorded(a), Self::Recorded(b)) => a == b,
            (Self::First(a), Self::First(b)) => a.session == b.session && same_slot_revision(a, b),
            (Self::Repoint(a, slot_a), Self::Repoint(b, slot_b)) => a == b && slot_a == slot_b,
            _ => false,
        }
    }

    fn ensure(self, db: &Db, key: &str, now: f64) -> Result<Train, Error> {
        match self {
            Self::Recorded(t) => {
                if let Some(no) = t.slot_no {
                    crate::merge::train::bind_train_source_in(
                        db,
                        &t,
                        &train_slot_named(db, key, no)?,
                        now,
                    )?;
                }
                Ok(t)
            }
            Self::First(s) => ensure_train_of_slot(db, key, &s, now),
            Self::Repoint(_, slot_no) => {
                ensure_train_of_slot(db, key, &train_slot_named(db, key, slot_no)?, now)
            }
        }
    }
}

/// Refused when GitHub already shows the train merged: what it carried settles on the next pass, and a verb that
/// changed the train now would send slots whose commits are in the base back to the queue. A declared train has no
/// pull request to read.
async fn refuse_merged_train(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
    pr: Option<i64>,
) -> Result<Option<crate::merge::gh::PrView>, Error> {
    let Some(pr) = pr else {
        return Ok(None);
    };
    let read = read_now(db, exec, github, key, repo, pr).await?;
    if read.state == PrState::Merged {
        return Err(Error::refused(format!(
            "{repo}#{pr} is already merged on GitHub: what it carried settles on overlord's next pass"
        )));
    }
    Ok(Some(read))
}

async fn train_add(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let carried = ctx
        .args
        .int("carried")
        .ok_or_else(|| Error::refused("name the slot to carry: --carried <n>"))?;
    let gate = Gate {
        does: "changes a merge train",
        instead: "a merge train is changed by its own session, the orchestrator or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let name = TrainName::of(&ctx)?;
    let (before_train, before_slot, before_own) = {
        let db = k.db();
        let (train, _) = name.for_add(&db, &k.key, &caller)?;
        let slot = train_slot_named(&db, &k.key, carried)?;
        train.carriage_target().check_add(&db, &k.key, &slot)?;
        let own = train
            .own_slot_no()
            .map(|no| train_slot_named(&db, &k.key, no))
            .transpose()?;
        (train, slot, own)
    };
    let github = DaemonGithub::shared(&ctx.env);
    let (repo, pr) = before_train.pull_request();
    let train_read = refuse_merged_train(&k.db, &ctx.exec, &github, &k.key, repo, pr).await?;
    // The train takes the head of the carriage's own open pull request, not the same number in another repository.
    let carried_read = match before_slot.pr {
        Some(pr) => {
            let read = read_now(&k.db, &ctx.exec, &github, &k.key, &before_slot.repo, pr).await?;
            if read.state != PrState::Open {
                return Err(Error::refused(format!(
                    "{}#{pr} is {}: only an open pull request is carried",
                    before_slot.repo,
                    read.state.as_str().to_lowercase()
                )));
            }
            Some(read)
        }
        None => None,
    };
    let (train, own, newly, slot) = {
        let db = k.db();
        db.tx(|_| {
            let (train, own) = name.for_add(&db, &k.key, &caller)?;
            if !train.matches(&before_train) {
                return Err(train_changed(&crate::merge::train::train_name(repo, pr)));
            }
            let mut slot = train_slot_named(&db, &k.key, carried)?;
            crate::merge::train::refuse_held_carriage(&db, &slot)?;
            if !same_slot_revision(&before_slot, &slot) {
                return Err(train_changed(&format!("slot {}", slot.label())));
            }
            if let Some(view) = &train_read {
                let current = train
                    .own_slot_no()
                    .map(|no| train_slot_named(&db, &k.key, no))
                    .transpose()?;
                if current != before_own {
                    return Err(train_changed(&crate::merge::train::train_name(repo, pr)));
                }
                let current = current.ok_or_else(|| {
                    Error::refused("the train's pull request needs its own live attached slot")
                })?;
                crate::merge::train::observe_train_input_in(&db, &current, view, ctx.now)?;
            }
            if let Some(view) = &carried_read {
                crate::merge::train::observe_train_input_in(&db, &slot, view, ctx.now)?;
            }
            train.carriage_target().check_add(&db, &k.key, &slot)?;
            let train = train.ensure(&db, &k.key, ctx.now)?;
            let read_head = carried_read.is_some();
            if let Some(head) = carried_read.map(|v| v.head).filter(|h| *h != slot.head_sha) {
                slot = crate::merge::slots::refresh(
                    &db,
                    &k.key,
                    carried,
                    &Update {
                        head: Some(head),
                        ..Update::default()
                    },
                    ctx.now,
                )?;
            }
            let newly = !register_carried(
                &db,
                &k.key,
                &train,
                std::slice::from_ref(&slot),
                true,
                ctx.now,
            )?
            .is_empty();
            if read_head && !slot.head_sha.is_empty() {
                set_carried_head(&db, &k.key, &train, carried, &slot.head_sha, ctx.now)?;
            }
            Ok((train, own, newly, slot))
        })?
    };
    if newly {
        let body = format!(
            "slot {} (`{}`) is carried by the merge train `{}` ({}): the train merges it, and overlord closes it with \
             \"Merged in {}\" and closes your task's ticket once the train merged. Do not attach it to a slot of its \
             own or merge it yourself.",
            slot.label(),
            slot.name(),
            train.name(),
            train.driver,
            train.label()
        );
        best_effort(
            "merge train add: carried session",
            tell_worker(&k.db, &notify, &slot, Some(&caller), &body).await,
        );
    }
    if !own {
        let body = format!(
            "{caller} put slot {} (`{}`) on your train `{}`: merge it into the train branch, push, and run your gate \
             again.",
            slot.label(),
            slot.name(),
            train.name()
        );
        best_effort(
            "merge train add: train session",
            tell_train(&k.db, &notify, &train, Some(&caller), &body, "train add").await,
        );
    }
    let out = train_view(&k.db(), &k.key, &train, ctx.now)?;
    crate::cli::json(out)
}

async fn train_drop(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let carried = ctx
        .args
        .int("carried")
        .ok_or_else(|| Error::refused("name the slot to take off: --carried <n>"))?;
    let note = js_trim(ctx.required("note")?).to_owned();
    if note.is_empty() {
        return Err(Error::refused("--note says its session why it was dropped"));
    }
    let gate = Gate {
        does: "changes a merge train",
        instead: "a merge train is changed by its own session, the orchestrator or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let name = TrainName::of(&ctx)?;
    let member = |db: &Db, id| {
        Ok::<_, Error>(
            members_of_train(db, &k.key, id)?
                .into_iter()
                .find(|m| m.slot_no == carried),
        )
    };
    let (before, before_member) = {
        let db = k.db();
        let (train, _) = name.recorded(&db, &k.key, &caller)?;
        let member = member(&db, train.id)?;
        (train, member)
    };
    let github = DaemonGithub::shared(&ctx.env);
    let _ = refuse_merged_train(
        &k.db,
        &ctx.exec,
        &github,
        &k.key,
        &before.repo,
        before.train_pr,
    )
    .await?;
    let (train, own, back, orchestrator) = {
        let db = k.db();
        db.tx(|_| {
            let (train, own) = name.reread(&db, &k.key, &caller, &before)?;
            if member(&db, train.id)? != before_member {
                return Err(train_changed(&format!("slot #{carried}")));
            }
            let back = drop_carried(&db, &k.key, &train, carried, &note, ctx.now)?;
            Ok((train, own, back, orchestrator_name(&db, &k.key)?))
        })?
    };
    let dropped = back;
    let back = dropped.slot;
    if let Some(others) = dropped.ended {
        let body = format!(
            "train `{}` ended locally after held slot {} was dropped: {note}. Do not reuse the combined branch or PR. \
             Its slots return to their own pull requests; the hold is unchanged.",
            train.name(),
            back.label()
        );
        best_effort(
            "merge train drop: train driver",
            tell_train(&k.db, &notify, &train, Some(&caller), &body, "train drop").await,
        );
        best_effort(
            "merge train drop: orchestrator",
            tell_train_orchestrator(&k.db, &notify, &train, Some(&caller), &body).await,
        );
        for slot in std::iter::once(&back).chain(&others) {
            let body = format!("{body}\n\n{}", train_return_state(slot));
            best_effort(
                "merge train drop: returned session",
                tell_worker(&k.db, &notify, slot, Some(&caller), &body).await,
            );
        }
        let out = slot_json(&k.db(), &back, ctx.now)?;
        return Ok(Output::Json(out));
    }
    let returned = train_return_state(&back);
    let body = format!(
        "slot {} (`{}`) was dropped from the merge train `{}` by {caller}: {note}\n\n{returned} \
         If you push a fix, review the exact pushed head with `/review` or `ocr delegate` and record it with \
         `merge_review`. `merge_status` says where the slot stands.",
        back.label(),
        back.name(),
        train.name()
    );
    best_effort(
        "merge train drop: dropped session",
        tell_worker(&k.db, &notify, &back, Some(&caller), &body).await,
    );
    if !own
        && let Err(e) = tell_train(
            &k.db,
            &notify,
            &train,
            Some(&caller),
            &format!(
                "{caller} dropped slot {} (`{}`) from your train `{}`: {note}\n\nRemove its commits from the train \
                 branch (revert them), push, and run your gate again. Review the exact new train head with `/review` \
                 or `ocr delegate` and record it with `merge_review`.",
                back.label(),
                back.name(),
                train.name()
            ),
            "train drop",
        )
        .await
    {
        tracing::info!("merge train drop: train session: {}", e.message());
    }
    if orchestrator.as_deref() != Some(caller.as_str()) {
        let body = format!(
            "{caller} dropped slot {} from the train `{}`: {note}\n\n{returned} The train goes on without it.",
            back.label(),
            train.name()
        );
        best_effort(
            "merge train drop: orchestrator",
            tell_train_orchestrator(&k.db, &notify, &train, Some(&caller), &body).await,
        );
    }
    let out = slot_json(&k.db(), &back, ctx.now)?;
    Ok(Output::Json(out))
}

fn train_return_state(slot: &Slot) -> String {
    if let Some(reason) = slot.hold.as_deref() {
        return format!("It remains held on its own slot: {reason}.");
    }
    match slot.state {
        SlotState::Ready => "It is ready again on its own head.".to_owned(),
        SlotState::Preparing => {
            "It is preparing on its own head. It needs a clean owner review on that head and \
                                 must pass the ready gate before it can land."
                .to_owned()
        }
        state => format!("It is back on its own in `{}`.", state.as_str()),
    }
}

/// `--slots`: each value is one slot number.
fn slot_numbers(texts: Option<&[String]>) -> Result<Vec<i64>, Error> {
    texts
        .unwrap_or_default()
        .iter()
        .map(|n| {
            js_trim(n)
                .parse::<i64>()
                .map_err(|_| Error::refused(format!("--slots takes a slot number, not {n:?}")))
        })
        .collect()
}

/// `merge train declare`: record a train on a repository's base before its own pull request exists.
async fn train_declare(mut ctx: Ctx) -> Result<Output, Error> {
    #[derive(serde::Serialize)]
    struct Declared {
        #[serde(flatten)]
        train: crate::merge::train::TrainView,
        branch: String,
    }

    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let repo_arg = ctx.args.str("repo").map(str::to_owned);
    let base_arg = ctx.args.str("base").map(str::to_owned);
    let driver_arg = ctx.args.str("driver").map(str::to_owned);
    let branch = ctx.args.str("branch").map(str::to_owned);
    let note = ctx
        .args
        .str("note")
        .map(js_trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned);
    let slots = slot_numbers(ctx.args.strs("slots"))?;
    let gate = Gate {
        does: "declares a merge train",
        instead: "a train is declared by the session that drives it, or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let repo = target_repo(&k.db, &ctx.exec, &k.key, repo_arg, &ctx.inputs).await?;
    let github = DaemonGithub::shared(&ctx.env);
    merge_auth(&k.db, &ctx.exec, &github, &k.key, &repo).await?;
    let facts = read_repo_now(&k.db, &ctx.exec, &github, &k.key, &repo).await?;
    let repo = facts.repo;
    let base = base_arg.unwrap_or(facts.default_branch);
    let driver = driver_arg.unwrap_or_else(|| caller.clone());
    // A session declares its own train; naming another driver is the main session's or the orchestrator's.
    if driver != caller {
        let db = k.db();
        let may = caller == main_name(&db, &k.key)?
            || orchestrator_name(&db, &k.key)?.as_deref() == Some(caller.as_str());
        if !may {
            return Err(Error::refused(format!(
                "{caller} declares a train for another session only as the main session or the orchestrator"
            )));
        }
    }
    let (train, taken) = declare_train(
        &k.db(),
        &k.key,
        &NewTrain {
            repo: &repo,
            repo_id: facts.id,
            base: &base,
            driver: &driver,
            branch: branch.as_deref(),
            slots: &slots,
            note: note.as_deref(),
        },
        ctx.now,
    )?;
    for s in &taken {
        let body = format!(
            "slot {} (`{}`) is carried by the merge train `{}` ({driver}): the train merges it once its own pull \
             request is attached and called, and overlord closes it with \"Merged in {}\". Do not attach it to a slot \
             of its own or merge it yourself. New commits on it: message {driver} to merge them into the train.",
            s.label(),
            s.name(),
            train.name(),
            train.label()
        );
        best_effort(
            "merge train declare: carried session",
            tell_worker(&k.db, &notify, s, Some(&caller), &body).await,
        );
    }
    let branch = crate::merge::train::declared_branch(&k.db(), &train)?
        .ok_or_else(|| Error::internal(format!("train {} has no output binding", train.id)))?;
    let body = format!(
        "{caller} declared the merge train `{}` on {repo} {base}: it carries {} and has no pull request yet. \
         {driver} builds it on `{branch}` and attaches its pull request to a slot.",
        train.name(),
        if slots.is_empty() {
            "nothing yet".to_owned()
        } else {
            slots
                .iter()
                .map(|n| format!("#{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    best_effort(
        "merge train declare: orchestrator",
        tell_train_orchestrator(&k.db, &notify, &train, Some(&caller), &body).await,
    );
    crate::cli::json(Declared {
        train: train_view(&k.db(), &k.key, &train, ctx.now)?,
        branch,
    })
}

/// `merge train end`: end a train nothing will finish; what it carried goes back to the queue on its own heads.
async fn train_end(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let note = js_trim(ctx.required("note")?).to_owned();
    let gate = Gate {
        does: "ends a merge train",
        instead: "a train is ended by its own driver, the orchestrator or the main session",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let name = TrainName::of(&ctx)?;
    let (before, _) = name.recorded(&k.db(), &k.key, &caller)?;
    let github = DaemonGithub::shared(&ctx.env);
    let _ = refuse_merged_train(
        &k.db,
        &ctx.exec,
        &github,
        &k.key,
        &before.repo,
        before.train_pr,
    )
    .await?;
    let (ended, back) = {
        let db = k.db();
        db.tx(|_| {
            let (train, _) = name.reread(&db, &k.key, &caller, &before)?;
            end_train(&db, &k.key, train.id, &note, ctx.now)
        })?
    };
    for s in &back {
        let body = format!(
            "slot {} (`{}`) was carried by the merge train `{}`, which {caller} ended: {note}\n\n{}",
            s.label(),
            s.name(),
            ended.name(),
            train_return_state(s)
        );
        best_effort(
            "merge train end: carried session",
            tell_worker(&k.db, &notify, s, Some(&caller), &body).await,
        );
    }
    let body = format!(
        "{caller} ended the merge train `{}`: {note}\n\n{}",
        ended.name(),
        if back.is_empty() {
            "It carried no slots.".to_owned()
        } else {
            let states = back
                .iter()
                .map(|slot| format!("{} `{}`", slot.label(), slot.state.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Its slots return to the queue: {states}.")
        }
    );
    best_effort(
        "merge train end: orchestrator",
        tell_train_orchestrator(&k.db, &notify, &ended, Some(&caller), &body).await,
    );
    let out = train_view(&k.db(), &k.key, &ended, ctx.now)?;
    crate::cli::json(out)
}

/// Tell the train's driver `body` (its own session), for the drops and adds it must act on. A driver with no live
/// session is told nothing, as any worker without one (`tell_worker` logs it).
async fn tell_train(
    db: &Arc<Mutex<Db>>,
    notify: &RpcNotify,
    train: &Train,
    sender: Option<&str>,
    body: &str,
    what: &str,
) -> Result<bool, Error> {
    let s = match train_slot(&lock(db), &train.workspace, train)? {
        Some(s) => s,
        None => train.driver_slot(),
    };
    if !tell_worker(db, notify, &s, sender, body).await? {
        tracing::info!(
            "merge {what}: {}: its driver not told, no live session",
            train.name(),
        );
    }
    Ok(true)
}

/// Tell the orchestrator `body` about a train: what a declaration, a drop and an end are reported through. A train
/// with no pull request has no slot, so the notice names the base and the driver.
async fn tell_train_orchestrator(
    db: &Arc<Mutex<Db>>,
    notify: &RpcNotify,
    train: &Train,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let s = match train_slot(&lock(db), &train.workspace, train)? {
        Some(s) => s,
        None => train.driver_slot(),
    };
    tell_orchestrator(db, notify, &s, sender, body).await
}

/// `merge admin ask`: the main session, on the user's word, or the user gives `session` a yes for one pull request (under
/// `ask-every-time`) or its repository (under the two lasting levels). A session never gives itself one
/// (`merge admin request` is what it calls). Under `off` it gives nothing and answers that no yes or approval is
/// needed (the land merges past the policy by itself); refused under `on`.
async fn admin_ask(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let repo = ctx.required("repo")?.to_owned();
    let pr = ctx.args.int("pr").unwrap_or(0);
    let session = ctx.required("session")?.to_owned();
    let gate = Gate {
        does: "gives a `--admin` yes",
        instead: "ask the main session to relay the user's yes (`merge admin request`)",
    };
    let by = require_main_or_user(&k.db, &k.key, &gate, &k.caller)?
        .unwrap_or_else(|| "the user".to_owned());
    let given = {
        let db = k.db();
        if stance(admin_grants::level(&db, &k.key)?) == Stance::Allow {
            return Ok(no_yes_needed(
                ADMIN_MERGE,
                &format!(
                    "overlord's land merges {repo}#{pr} past its base branch policy by itself and records the \
                     skipped review on its ticket"
                ),
            ));
        }
        admin_grants::grant(&db, &k.key, &repo, pr, &session, &by, ctx.now)?
    };
    Ok(Output::Json(
        serde_json::to_value(given).map_err(Error::internal)?,
    ))
}

/// A ladder `ask`'s answer at `off`: no yes is given and none, nor the user's approval, is needed.
fn no_yes_needed(setting: &str, what: &str) -> Output {
    Output::Json(serde_json::json!({
        "level": "off",
        "approval_needed": false,
        "note": format!("`{setting}` is `off`: no yes and no approval is needed; {what}."),
    }))
}

/// `merge admin request`: a session asks the main session for a `--admin` yes on its pull request; the request is
/// recorded on the ticket and the main session is told. It gives the session nothing.
async fn admin_request(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let repo = ctx.required("repo")?.to_owned();
    let pr = ctx.args.int("pr").unwrap_or(0);
    let gate = Gate {
        does: "requests a `--admin` yes",
        instead: "request it from the session that holds the pull request's slot",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let level = {
        let db = k.db();
        admin_grants::request(&db, &k.key, &repo, pr, &caller, ctx.now)?
    };
    let subject = format!("{repo}#{pr}");
    let body = format!(
        "{caller} asks for `gh pr merge --admin` on {subject} (it skips the code-owner review); `merge.admin` is \
         `{level}`. If the user says yes: `merge admin ask --repo {repo} --pr {pr} --session {caller}`."
    );
    let notice = Notice {
        tag: "merge-admin",
        subject: &subject,
        from: &caller,
        body: &body,
    };
    let told = tell_main(&notify, &k.db, &k.key, &notice).await.is_ok();
    Ok(Output::Json(serde_json::json!({
        "repo": repo,
        "pr": pr,
        "level": level,
        "main_told": told,
    })))
}

/// One kind of yes a session may revoke: the gate's `does` and the word the own-yes refusal names it by.
struct YesKind {
    does: &'static str,
    word: &'static str,
}

const ADMIN_YES: YesKind = YesKind {
    does: "revokes a `--admin` yes",
    word: "`--admin`",
};
const PUSH_YES: YesKind = YesKind {
    does: "revokes a push yes",
    word: "push",
};

/// Who revokes and whose yeses: the user ends any session's (`given`, or every one); the main session likewise; any
/// other session only its own.
fn revoker(
    k: &Keyed,
    given: Option<String>,
    kind: &YesKind,
) -> Result<(String, Option<String>), Error> {
    if k.caller.claimed_session().is_none() {
        return Ok(("the user".to_owned(), given));
    }
    let caller = require_session(
        &k.db,
        &k.key,
        &Gate {
            does: kind.does,
            instead: "the main session, the user, or the session the yes was given to",
        },
        &k.caller,
    )?;
    if caller == main_name(&k.db(), &k.key)? {
        Ok((caller, given))
    } else if given.as_deref().is_none_or(|s| s == caller) {
        Ok((caller.clone(), Some(caller)))
    } else {
        Err(Error::refused(format!(
            "{caller} drops only its own {} yes: only the main session or the user ends another session's",
            kind.word
        )))
    }
}

/// `merge admin revoke`: the main session and the user end the yeses of a repository, naming whose; a session drops its own.
/// Answers how many were live.
async fn admin_revoke(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let repo = ctx.required("repo")?.to_owned();
    let given = ctx.args.str("session").map(str::to_owned);
    let (by, session) = revoker(&k, given, &ADMIN_YES)?;
    let ended = {
        let db = k.db();
        admin_grants::revoke(&db, &k.key, &repo, session.as_deref(), &by, ctx.now)?
    };
    Ok(Output::Json(serde_json::json!({
        "repo": repo,
        "session": session,
        "revoked": ended,
    })))
}

/// `merge admin status`: the level, its window and every live grant.
fn admin_status(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    assert_workspace(db, key)?;
    let grants = admin_grants::grants(db, key, ctx.now)?;
    Ok(Output::Json(serde_json::json!({
        "level": admin_grants::level(db, key)?,
        "window_minutes": admin_grants::window_minutes(db, key)?,
        "grants": grants,
    })))
}

/// The tips a force push request or yes names (`--old`, `--new`), when it names them.
fn tips_of(ctx: &Ctx) -> (Option<String>, Option<String>) {
    (
        ctx.args.str("old").map(str::to_owned),
        ctx.args.str("new").map(str::to_owned),
    )
}

/// `merge push ask`: the main session, on the user's word, or the user gives `session` a yes to `git push` to a
/// protected `branch` of `repo` ([`push_grants`]). A session never gives itself one (`merge push request` is what it
/// calls). Under `off` it gives nothing and answers that no yes or approval is needed; refused under `on`. With
/// `--force` it gives a yes to FORCE-push that branch once, only under `guard.push-force` `ask`
/// ([`push_grants::grant_force`]).
async fn push_ask(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let repo = ctx.required("repo")?.to_owned();
    let branch = ctx.required("branch")?.to_owned();
    let session = ctx.required("session")?.to_owned();
    let force = ctx.args.flag("force");
    let (old, new) = tips_of(&ctx);
    let gate = Gate {
        does: "gives a push yes",
        instead: "ask the main session to relay the user's yes (`merge push request`)",
    };
    let by = require_main_or_user(&k.db, &k.key, &gate, &k.caller)?
        .unwrap_or_else(|| "the user".to_owned());
    if force {
        let db = k.db();
        let tips = push_grants::Tips {
            old: old.as_deref(),
            new: new.as_deref(),
        };
        let given =
            push_grants::grant_force(&db, &k.key, &repo, &branch, &session, tips, &by, ctx.now)?;
        return Ok(Output::Json(
            serde_json::to_value(given).map_err(Error::internal)?,
        ));
    }
    let given = {
        let db = k.db();
        if stance(push_grants::level(&db, &k.key)?) == Stance::Allow {
            return Ok(no_yes_needed(
                PROTECTED_PUSH,
                &format!("{session}'s plain push to {branch} of {repo} already goes through"),
            ));
        }
        push_grants::grant(&db, &k.key, &repo, &branch, &session, &by, ctx.now)?
    };
    Ok(Output::Json(
        serde_json::to_value(given).map_err(Error::internal)?,
    ))
}

/// `merge push request`: a session asks the main session for a yes to push to a protected branch; the request is
/// recorded on its ticket and the main session is told. It gives the session nothing.
async fn push_request(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let repo = ctx.required("repo")?.to_owned();
    let branch = ctx.required("branch")?.to_owned();
    let force = ctx.args.flag("force");
    let (old, new) = tips_of(&ctx);
    let gate = Gate {
        does: "requests a push yes",
        instead: "ask the session that holds the work to request it",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let (level, body) = if force {
        let tips = push_grants::Tips {
            old: old.as_deref(),
            new: new.as_deref(),
        };
        let mode = {
            let db = k.db();
            push_grants::request_force(&db, &k.key, &repo, &branch, &caller, tips, ctx.now)?
        };
        let shown =
            |sha: Option<&str>| sha.map_or_else(|| "unknown".to_owned(), |s| format!("`{s}`"));
        let flags = [("old", &old), ("new", &new)]
            .iter()
            .filter_map(|(name, sha)| sha.as_ref().map(|s| format!(" --{name} {s}")))
            .collect::<String>();
        (
            mode,
            format!(
                "{caller} asks to FORCE-push `{branch}` of {repo}: it rewrites the branch's history (old tip {}, new tip \
                 {}). `{FORCE_PUSH}` is `{mode}`; the yes covers one force push (with an old tip, only a lease pinning \
                 it) and stands for the `{PROTECTED_PUSH}` yes. If the user says yes: `merge push ask --repo {repo} --branch {branch} --session {caller} \
                 --force{flags}`.",
                shown(old.as_deref()),
                shown(new.as_deref()),
            ),
        )
    } else {
        let level = {
            let db = k.db();
            push_grants::request(&db, &k.key, &repo, &branch, &caller, ctx.now)?
        };
        (
            level,
            format!(
                "{caller} asks to `git push` to `{branch}` of {repo} (a plain push; a force push is asked with `force`, \
                 a deletion stays refused); `{PROTECTED_PUSH}` is `{level}`. If the user says yes: `merge push ask \
                 --repo {repo} --branch {branch} --session {caller}`."
            ),
        )
    };
    let subject = if force {
        format!("{repo}@{branch} (force)")
    } else {
        format!("{repo}@{branch}")
    };
    let notice = Notice {
        tag: "merge-push",
        subject: &subject,
        from: &caller,
        body: &body,
    };
    let told = tell_main(&notify, &k.db, &k.key, &notice).await.is_ok();
    Ok(Output::Json(serde_json::json!({
        "repo": repo,
        "branch": branch,
        "force": force,
        "level": level,
        "main_told": told,
    })))
}

/// `merge push revoke`: the main session and the user end the push yeses of a repository (of one branch when named),
/// naming whose; a session drops its own. Answers how many were live.
async fn push_revoke(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let repo = ctx.required("repo")?.to_owned();
    let branch = ctx.args.str("branch").map(str::to_owned);
    let given = ctx.args.str("session").map(str::to_owned);
    let (by, session) = revoker(&k, given, &PUSH_YES)?;
    let ended = {
        let db = k.db();
        push_grants::revoke(
            &db,
            &k.key,
            &repo,
            branch.as_deref(),
            session.as_deref(),
            &by,
            ctx.now,
        )?
    };
    Ok(Output::Json(serde_json::json!({
        "repo": repo,
        "branch": branch,
        "session": session,
        "revoked": ended,
    })))
}

/// `merge push status`: the level, its window and every live push yes.
fn push_status(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    assert_workspace(db, key)?;
    let grants = push_grants::grants(db, key, ctx.now)?;
    Ok(Output::Json(serde_json::json!({
        "level": push_grants::level(db, key)?,
        "window_minutes": push_grants::window_minutes(db, key)?,
        "grants": grants,
        "force_mode": push_grants::force_mode(db, key)?,
        "force_grants": push_grants::force_grants(db, key)?,
    })))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("merge order", Handler::async_fn(order))?;
    registry.set("merge attach", Handler::async_fn(attach))?;
    registry.set("merge update", Handler::async_fn(update))?;
    registry.set("merge review", Handler::async_fn(review))?;
    registry.set("merge cancel", Handler::async_fn(cancel))?;
    registry.set("merge status", Handler::sync(|ctx| status(&ctx)))?;
    registry.set("merge plan", Handler::sync(|ctx| plan_verb(&ctx)))?;
    registry.set("merge call", Handler::async_fn(call))?;
    registry.set("merge revoke", Handler::async_fn(revoke))?;
    registry.set("merge approve", Handler::async_fn(approve))?;
    registry.set(
        "merge allow-mass-deletion",
        Handler::async_fn(allow_mass_deletion),
    )?;
    registry.set("merge waive", Handler::async_fn(waive))?;
    registry.set("merge extend", Handler::async_fn(extend))?;
    registry.set("merge push ask", Handler::async_fn(push_ask))?;
    registry.set("merge push request", Handler::async_fn(push_request))?;
    registry.set("merge push revoke", Handler::async_fn(push_revoke))?;
    registry.set("merge push status", Handler::sync(|ctx| push_status(&ctx)))?;
    registry.set("merge train declare", Handler::async_fn(train_declare))?;
    registry.set("merge train end", Handler::async_fn(train_end))?;
    registry.set("merge train add", Handler::async_fn(train_add))?;
    registry.set("merge train drop", Handler::async_fn(train_drop))?;
    registry.set("merge admin ask", Handler::async_fn(admin_ask))?;
    registry.set("merge admin request", Handler::async_fn(admin_request))?;
    registry.set("merge admin revoke", Handler::async_fn(admin_revoke))?;
    registry.set(
        "merge admin status",
        Handler::sync(|ctx| admin_status(&ctx)),
    )?;
    Ok(())
}
