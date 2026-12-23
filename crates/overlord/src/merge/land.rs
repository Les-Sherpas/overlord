//! The land: what overlordd does with a called slot, so no merge waits on a model's turn. Each round of the slots pass
//! ([`super::pass`]) takes every called slot one step on, reading its pull request off GitHub as the repository's `gh`
//! account ([`decide`] picks the step from what it read):
//!
//! 1. A branch behind its base is brought up to date through GitHub's update-branch API, once per call when it is
//!    behind, and again whenever GitHub's branch protection says it must be (`BEHIND`). The merge commit GitHub makes
//!    is adopted as the slot's head ([`adopt_update`]): its first parent is the head the land updated, so it is the
//!    reviewed patch on a newer base, never a push. Each update restarts the call's deadline.
//! 2. It waits for every check on that head that gates it (`merge.ignored-checks` left out) to finish green, and for
//!    every check the base requires (`gh::required_checks`) to report on it: a CI that never builds the head (one that
//!    missed GitHub's event for the update's merge commit) would leave GitHub blocking the merge. A head no check at
//!    all reported on is never merged either. One still missing [`REQUIRED_CHECKS_MISSING_SECONDS`] after the land took
//!    the head sends the slot back to its session, to start its CI with a new commit. écluse's own check run never
//!    counts (`ready_gate::own_checks`).
//! 3. It merges through the GitHub API with the repository's method, pinned to that head: a squash's subject and body
//!    are the Conventional Commit message `merge call` checked, read again now. The mass-deletion gate runs again on
//!    that head first.
//!
//! Before any of these, a head that changes a sequenced path its base changed since the branch point
//! (`super::sequenced`, checked this round) is renumbered by the orchestrator, never sent back ([`super::renumber`]).
//! The land merges the renumbered head once its checks are green.
//!
//! It reads GitHub through [`super::gh`] and sends legacy writes through [`LegacyWrite`]; its writes to the slot
//! are compare-and-sets on the called head ([`change_called`]).
//!
//! What only the slot's session can fix sends the slot back to `preparing`, its session told what to do and the
//! orchestrator told it came back ([`SendBack`]): a draft, a conflict with the base, a mass deletion, a title that is
//! no Conventional Commit. A red check on the landing head settles as `ci-red` (`slots::settle`), whose notices
//! `ci_red` sends. A merge GitHub's base branch policy blocks (a required code-owner review) goes back to `ready` and
//! is the orchestrator's to raise, unless `merge.admin` lets overlord land past it for the slot's session
//! (`admin_grants::allowed`), when the merge runs as the person who runs this Overlord (`github.user`,
//! `attach::policy_bypass_auth`), never another person's account nor overlordd's App, and is recorded on the ticket.
//! The step a land is at is the slot's `note` (`landing: …`), what `merge_status` and the board show.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::conventional::{MergedPr, SquashMessage, squash_message};
use overlord_core::exec::Exec;
use overlord_core::github::{Ci, CiCheck, PrState};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::attach::{
    not_conventional, policy_bypass_auth, read_now, read_repo_now, repo_auth,
    squash_subject_required,
};
use super::ci::{ci_gating, missing_required, slot_ci, uncovered};
use super::ecluse::Lanes;
use super::execution::legacy::{LegacyPermit, LegacyRefusal, LegacyWrite};
use super::facts::head_facts;
use super::gh::{LandView, behind_by, parents, read_land_view, required_checks};
use super::gh_rest::PullIdentity;
use super::policy::MergeMethod;
use super::ready_gate::{Checkless, own_checks};
use super::renumber::{RENUMBERED, ask_renumber, renumber_asked_on};
use super::sequenced::{Collision, Sequenced};
use super::slots::{
    CalledChange, Settled, Slot, SlotState, change_called, event, event_since, restarted_deadline,
    settle, slot_of_no, tell_orchestrator, tell_worker,
};
use super::train::carried_prs;
use crate::github_app::daemon::GhAuth;
use crate::sha::short;
use crate::swarm::Swarm;

/// The land brought the slot's branch up to date with its base: detail, the head it updated.
pub const UPDATED: &str = "land-updated";
/// The PR owner must update this head because available APIs cannot pin both the PR identity and its head.
const UPDATE_REQUIRED: &str = "land-owner-update-required";
/// The merge commit an update made became the slot's head: detail, that head.
pub const ADOPTED: &str = "land-adopted";
/// The land merged the pull request: detail, the merge commit GitHub made.
pub const MERGED: &str = "land-merged";
/// The land sent the slot back to its session: detail, `<head> <why>`.
pub const SENT_BACK: &str = "land-sent-back";
/// GitHub's base branch policy blocks the merge and `merge.admin` does not let the land past it: detail, the head.
pub const BLOCKED: &str = "land-blocked";
/// GitHub refused a merge or an update the land asked for: detail, `<head> <GitHub's words>`.
pub const REFUSED: &str = "land-refused";
/// A land step failed before it could act (GitHub could not be read as the repository's account, an answer it could
/// not parse): detail, `<head> <why>`. The slot stays called and the next round tries again; the orchestrator is told
/// once per head and cause, so a land that cannot run never sits silent until its call runs out.
pub const FAILED: &str = "land-failed";

/// How long a check the base requires, or any check at all, may be missing from a head the land took (called, updated, renumbered) before
/// the land takes it for a CI that will never build that head: Woodpecker posts its pending statuses within a minute
/// of the event, so ten minutes without one is an event it never got or dropped.
pub const REQUIRED_CHECKS_MISSING_SECONDS: f64 = 600.0;

/// What the land knows of a called slot this round, the input of [`decide`].
#[derive(Debug, Clone, PartialEq)]
pub struct LandFacts<'a> {
    pub view: &'a LandView,
    /// The gating checks on the head, the red ones an override on that head covers left out.
    pub ci: &'a Ci,
    /// The checks the base requires that never reported on the head (`ci::missing_required`); read only once `ci` is
    /// neither red nor running.
    pub missing_required: &'a [String],
    /// Whether a head no check ran on may merge: its repository runs no CI on its base, or a `ci_override` on this head
    /// covers it. The repository is read only for a head with no check at all.
    pub checkless: Checkless,
    /// Seconds since the land took this head: its adoption from the land's update or the orchestrator's renumber,
    /// else the call.
    pub watched_for: f64,
    /// How many commits the base has that the head lacks; `None` when not read (an update already ran this call).
    pub behind_by: Option<i64>,
    /// The land already brought the branch up to date during this call.
    pub updated_this_call: bool,
    /// The files the head changes were read (`merge_head_facts`): the migration check ran on it.
    pub head_facts_read: bool,
    /// `merge.admin` lets the land merge past a blocking base branch policy for this slot.
    pub admin_allowed: bool,
    /// What this round's check of its sequenced paths found on the head.
    pub sequenced: &'a Sequenced,
    /// When the orchestrator was asked, during this call, to renumber this head; `None` when it was not.
    pub renumber_asked_at: Option<f64>,
}

/// What only the slot's session can fix: the slot goes back to `preparing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendBack {
    Draft,
    /// The branch conflicts with its base, in GitHub's words when it gave them.
    Conflict(String),
    /// The mass-deletion gate's refusal.
    MassDeletion(String),
    /// Why the title or a `Changelog:` line is no Conventional Commit, and its fix.
    NotConventional(String),
    /// The checks the base requires that never reported on the head within [`REQUIRED_CHECKS_MISSING_SECONDS`].
    ChecksNeverRan(Vec<String>),
    /// No check at all reported on the head within [`REQUIRED_CHECKS_MISSING_SECONDS`].
    NoChecks,
}

impl SendBack {
    /// The short reason, as the slot's note, its event and the orchestrator's notice say it.
    fn reason(&self, base: &str) -> String {
        match self {
            SendBack::Draft => "its pull request is a draft".to_owned(),
            SendBack::Conflict(_) => format!("it conflicts with {base}"),
            SendBack::MassDeletion(_) => "its head deletes the repository".to_owned(),
            SendBack::NotConventional(_) => {
                "its squash message is no Conventional Commit".to_owned()
            }
            SendBack::ChecksNeverRan(_) => {
                format!("the checks {base} requires never started on its head")
            }
            SendBack::NoChecks => "no check ever started on its head".to_owned(),
        }
    }

    /// What the slot's session is told to do.
    fn worker_body(&self, slot: &Slot) -> String {
        let label = slot.label();
        let pr = slot.pr.unwrap_or(0);
        let fix = match self {
            SendBack::Draft => format!(
                "its pull request is a draft, which overlord never lands. Mark it ready for review (`gh pr ready {pr} \
                 --repo {}`), then mark the slot ready again (`merge_update` with `ready: true`).",
                slot.repo
            ),
            SendBack::Conflict(why) => format!(
                "it conflicts with {base} ({why}). `git fetch origin` and `git rebase origin/{base}`, resolve every \
                 conflict, rerun your gate, `git push --force-with-lease`, give the slot its new `head` \
                 (`merge_update`), then run and record a review of that exact head with `merge_review`.",
                base = slot.base
            ),
            SendBack::MassDeletion(refusal) => format!(
                "{refusal} Then push the fix, review the new head and record the verdict with `merge_review`; or, once \
                 the deletion is allowed, mark it ready again (`merge_update` with `ready: true`)."
            ),
            SendBack::NotConventional(why) => {
                format!("{why}; then mark it ready again (`merge_update` with `ready: true`).")
            }
            SendBack::ChecksNeverRan(missing) => format!(
                "the checks {base} requires never reported on its head {head} in {minutes} minutes ({names}): its CI \
                 never built that commit, so GitHub blocks the merge. Start the CI with a new commit on that head: \
                 `git pull --ff-only` on your branch (it fetches {head}), `git commit --allow-empty -m \"ci: run the \
                 required checks\"`, `git push`, give the slot its new `head` (`merge_update`), then review that \
                 head and record the verdict with `merge_review`.",
                base = slot.base,
                head = short(&slot.head_sha),
                minutes = REQUIRED_CHECKS_MISSING_SECONDS / 60.0,
                names = missing.join(", ")
            ),
            SendBack::NoChecks => format!(
                "no check reported on its head {head} in {minutes} minutes: nothing shows it builds, and overlord never \
                 lands such a head. Start the CI with a new commit on that head: `git pull --ff-only` on your branch (it \
                 fetches {head}), `git commit --allow-empty -m \"ci: run the checks\"`, `git push`, give the slot its \
                 new `head` (`merge_update`), then review it and record the verdict with `merge_review`.",
                head = short(&slot.head_sha),
                minutes = REQUIRED_CHECKS_MISSING_SECONDS / 60.0,
            ),
        };
        format!("slot {label} came back from its land: {fix}")
    }
}

/// The land's next step for a called slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LandStep {
    /// Nothing to do this round: why, as the slot's note says it.
    Wait(String),
    /// Bring the branch up to date with its base.
    Update,
    /// Ask the orchestrator to renumber this sequenced entry onto the base.
    Renumber(Collision),
    /// Its checks are red: it settles `ci-red`.
    Red(Vec<CiCheck>),
    /// Back to the slot's session.
    SendBack(SendBack),
    /// GitHub's base branch policy blocks the merge and `merge.admin` does not let the land past it.
    Blocked,
    /// Merge it now.
    Merge,
}

/// The land's next step from what it read. Pure: the order of the checks is the land's contract.
pub fn decide(f: &LandFacts<'_>) -> LandStep {
    let v = f.view;
    if v.state != PrState::Open {
        return LandStep::Wait(format!(
            "its pull request is {}",
            v.state.as_str().to_ascii_lowercase()
        ));
    }
    if v.is_draft || v.merge_state_status == "DRAFT" {
        return LandStep::SendBack(SendBack::Draft);
    }
    // Before the conflict and the update: a renumber is what resolves the conflict a sequenced entry makes.
    match f.sequenced {
        Sequenced::Collides(c) if f.renumber_asked_at.is_some() => {
            return LandStep::Wait(format!(
                "waiting for the orchestrator to renumber `{}` onto {}",
                c.entry, v.base
            ));
        }
        Sequenced::Collides(c) => return LandStep::Renumber(c.clone()),
        Sequenced::Unread if f.head_facts_read => {
            return LandStep::Wait(format!(
                "reading which sequenced paths {} changes",
                short(&v.head)
            ));
        }
        Sequenced::Unread | Sequenced::Clear => {}
    }
    if v.mergeable == "CONFLICTING" || v.merge_state_status == "DIRTY" {
        return LandStep::SendBack(SendBack::Conflict(String::new()));
    }
    let behind = f.behind_by.is_some_and(|n| n > 0);
    if v.merge_state_status == "BEHIND" || (!f.updated_this_call && behind) {
        return LandStep::Update;
    }
    if f.ci.is_red() {
        return LandStep::Red(f.ci.red.clone());
    }
    if !f.ci.pending.is_empty() {
        return LandStep::Wait(format!(
            "waiting for {} on {}",
            plural(f.ci.pending.len(), "check"),
            short(&v.head)
        ));
    }
    if !f.missing_required.is_empty() {
        if f.watched_for >= REQUIRED_CHECKS_MISSING_SECONDS {
            return LandStep::SendBack(SendBack::ChecksNeverRan(f.missing_required.to_vec()));
        }
        return LandStep::Wait(format!(
            "waiting for {} {} requires to start on {}",
            plural(f.missing_required.len(), "check"),
            v.base,
            short(&v.head)
        ));
    }
    if f.ci.total == 0 && f.checkless == Checkless::Refused {
        if f.watched_for >= REQUIRED_CHECKS_MISSING_SECONDS {
            return LandStep::SendBack(SendBack::NoChecks);
        }
        return LandStep::Wait(format!("waiting for checks to start on {}", short(&v.head)));
    }
    if v.mergeable == "UNKNOWN" || v.merge_state_status == "UNKNOWN" {
        return LandStep::Wait("GitHub is still working out whether it merges".to_owned());
    }
    if !f.head_facts_read {
        return LandStep::Wait(format!("reading what {} changes", short(&v.head)));
    }
    if v.merge_state_status == "BLOCKED" && !f.admin_allowed {
        return LandStep::Blocked;
    }
    LandStep::Merge
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// Adopt `github_head` as called `slot`'s head when the land's own update made it: an update of `slot`'s head was asked
/// during this call, and `github_head` is a merge commit whose first parent is that head. The call's deadline restarts,
/// and an override of red checks on the old head carries over. True when adopted; any other move of a called slot's
/// head is a push, which `slots::settlement` sends back to `preparing`.
pub async fn adopt_update(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    github_head: &str,
    now: f64,
) -> Result<bool, Error> {
    if slot.state != SlotState::Called
        || github_head == slot.head_sha
        || !crate::sha::is_sha40(github_head)
    {
        return Ok(false);
    }
    {
        let db = s.db();
        let since = slot.called_ts.unwrap_or(f64::MAX);
        if event_since(
            &db,
            &slot.workspace,
            slot.slot_no,
            UPDATED,
            Some(&slot.head_sha),
            since,
        )?
        .is_none()
        {
            return Ok(false);
        }
    }
    let auth = repo_auth(&s.db, exec, &s.github, &slot.workspace, &slot.repo).await?;
    let (reader, repo, head) = (Arc::clone(exec), slot.repo.clone(), github_head.to_owned());
    let read =
        tokio::task::spawn_blocking(move || parents(reader.as_ref(), auth.env(), &repo, &head))
            .await
            .map_err(Error::internal)??;
    if read.len() != 2 || read.first() != Some(&slot.head_sha) {
        return Ok(false);
    }
    let db = s.db();
    let expires = restarted_deadline(&db, slot, now)?;
    let note = format!(
        "landing: {} is up to date with {}",
        short(github_head),
        slot.base
    );
    db.tx(|_| -> Result<bool, Error> {
        let adopt = CalledChange::AdoptUpdate {
            head: github_head,
            expires,
            note: &note,
        };
        if !change_called(&db, slot, adopt, now)? {
            return Ok(false);
        }
        event(
            &db,
            &slot.workspace,
            slot.slot_no,
            now,
            ADOPTED,
            github_head,
        )?;
        Ok(true)
    })
}

/// The head of `slot`'s branch as its session or the orchestrator's renumber pushed it: its head with every merge commit
/// the land's own update made ([`adopt_update`], logged [`ADOPTED`]) walked back to the head that update started from.
/// Its merge base with the base branch is the branch point a sequenced path is compared from.
pub fn branch_head(db: &Db, slot: &Slot) -> Result<String, Error> {
    let mut head = slot.head_sha.clone();
    // Each step follows one logged update back; a call holds at most a few, so the bound only ends a corrupt chain.
    for _ in 0..64 {
        let adopted_ts: Option<f64> = db
            .conn()
            .query_row(
                "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
                params![slot.workspace, slot.slot_no, ADOPTED, head],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(adopted_ts) = adopted_ts else {
            break;
        };
        let updated: Option<String> = db
            .conn()
            .query_row(
                "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts<=?4
                 ORDER BY ts DESC, id DESC LIMIT 1",
                params![slot.workspace, slot.slot_no, UPDATED, adopted_ts],
                |r| r.get(0),
            )
            .optional()?;
        match updated {
            Some(from) if from != head => head = from,
            _ => break,
        }
    }
    Ok(head)
}

/// Set a called slot's note to `landing: <text>` while it still lands `head`; never touches `updated_ts`, so a settle
/// that read the row before still applies.
fn note_step(db: &Db, slot: &Slot, text: &str, now: f64) -> Result<(), Error> {
    let note = format!("landing: {text}");
    change_called(db, slot, CalledChange::Note(&note), now)?;
    Ok(())
}

/// Take called slot `slot_no` one step on its land, given what this round's check of its sequenced paths found; a
/// failure is recorded on the slot ([`failed`]) and the next round tries again.
pub async fn land_slot(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    slot_no: i64,
    sequenced: &Sequenced,
    now: f64,
) {
    if let Err(e) = land(s, exec, lanes, key, slot_no, sequenced, now).await {
        tracing::info!("overlordd: slots {key}: #{slot_no}: land: {}", e.message());
        if let Err(e) = failed(s, key, slot_no, e.message(), now).await {
            tracing::warn!(
                "overlordd: slots {key}: #{slot_no}: land failure not recorded: {}",
                e.message()
            );
        }
    }
}

/// Called slot `slot_no`'s land step failed (`why`): its note says so, and the first time this head fails for this
/// cause a [`FAILED`] event is logged and the orchestrator told. A slot no longer called is left alone.
async fn failed(s: &Swarm, key: &str, slot_no: i64, why: &str, now: f64) -> Result<(), Error> {
    let (slot, first) = {
        let db = s.db();
        let Some(slot) = slot_of_no(&db, key, slot_no)?.filter(|t| t.state == SlotState::Called)
        else {
            return Ok(());
        };
        note_step(&db, &slot, &format!("failed: {why}"), now)?;
        let detail = format!("{} {why}", slot.head_sha);
        let first = !super::slots::event_logged(&db, key, slot_no, FAILED, &detail)?;
        if first {
            event(&db, key, slot_no, now, FAILED, &detail)?;
        }
        (slot, first)
    };
    if first {
        let body = format!(
            "slot {} (`{}`): its land failed on {}: {why}. Overlord tries again each round until its call runs out; \
             `merge_revoke` it if the cause will not clear.",
            slot.label(),
            slot.name(),
            short(&slot.head_sha)
        );
        tell_orchestrator(&s.db, s.notify.as_ref(), &slot, None, &body).await?;
    }
    Ok(())
}

/// What a land step reads of a called slot before it talks to GitHub.
struct LandInputs {
    slot: Slot,
    pr: i64,
    ignored: Vec<String>,
    covered: Vec<String>,
    /// A `ci_override` on the head covers "no check ran on it" (`ci::SlotCi::covers_no_checks_on`).
    overridden_checkless: bool,
    /// Overlord updated the head during this call.
    updated_this_call: bool,
    /// When the land took the head: its adoption from an update or a renumber during this call, else the call.
    head_since: f64,
}

/// The inputs of `land` for called slot `slot_no`; `None` when it is no longer called or has no pull request.
fn read_land_inputs(s: &Swarm, key: &str, slot_no: i64) -> Result<Option<LandInputs>, Error> {
    let db = s.db();
    let Some(slot) = slot_of_no(&db, key, slot_no)?.filter(|t| t.state == SlotState::Called) else {
        return Ok(None);
    };
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    let since = slot.called_ts.unwrap_or(f64::MAX);
    let updated_this_call = event_since(&db, key, slot_no, UPDATED, None, since)?.is_some();
    let adopted = event_since(&db, key, slot_no, ADOPTED, Some(&slot.head_sha), since)?;
    let renumbered = event_since(&db, key, slot_no, RENUMBERED, Some(&slot.head_sha), since)?;
    let head_since = adopted.into_iter().chain(renumbered).fold(since, f64::max);
    let slot_ci = slot_ci(&db, key, slot_no)?;
    let covered = slot_ci
        .as_ref()
        .map_or_default(|c| c.covered_on(&slot.head_sha).to_vec());
    let overridden_checkless = slot_ci.is_some_and(|c| c.covers_no_checks_on(&slot.head_sha));
    let ignored = super::gh::ignored_checks(&db, key)?;
    Ok(Some(LandInputs {
        slot,
        pr,
        ignored,
        covered,
        overridden_checkless,
        updated_this_call,
        head_since,
    }))
}

/// The checks `repo`'s `base` requires ([`required_checks`]), read as `auth`; and, for a `checkless` head (no check at
/// all on it), whether the repository runs no CI on that base (`ready_gate::no_ci_on_base`).
async fn read_required_checks(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    base: &str,
    checkless: bool,
) -> Result<(Vec<String>, bool), Error> {
    let (reader, repo, base, read_auth) = (
        Arc::clone(exec),
        repo.to_owned(),
        base.to_owned(),
        auth.clone(),
    );
    tokio::task::spawn_blocking(move || {
        let required = required_checks(reader.as_ref(), read_auth.env(), &repo, &base)?;
        let no_ci = checkless
            && super::ready_gate::no_ci_on_base(
                reader.as_ref(),
                read_auth.env(),
                &repo,
                &base,
                &required,
            )?;
        Ok((required, no_ci))
    })
    .await
    .map_err(Error::internal)?
}

/// Called `slot`'s pull request off GitHub, and how far its head is behind its base: not read once an update already
/// ran this call, nor for a head that moved or a pull request no longer open.
async fn read_land_pr(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    slot: &Slot,
    pr: i64,
    updated_this_call: bool,
) -> Result<(LandView, Option<i64>), Error> {
    let (reader, repo, head, read_auth) = (
        Arc::clone(exec),
        slot.repo.clone(),
        slot.head_sha.clone(),
        auth.clone(),
    );
    tokio::task::spawn_blocking(move || -> Result<(LandView, Option<i64>), Error> {
        let env = read_auth.env();
        let view = read_land_view(reader.as_ref(), &read_auth, &repo, pr)?;
        let behind = if updated_this_call || view.head != head || view.state != PrState::Open {
            None
        } else {
            Some(behind_by(
                reader.as_ref(),
                env,
                &repo,
                &view.base,
                &view.head,
            )?)
        };
        Ok((view, behind))
    })
    .await
    .map_err(Error::internal)?
}

/// What overlord recorded about called `slot`'s head, the [`LandFacts`] GitHub does not give.
struct Recorded {
    head_facts_read: bool,
    admin_allowed: bool,
    renumber_asked_at: Option<f64>,
}

fn read_recorded(db: &Db, key: &str, slot: &Slot, pr: i64, now: f64) -> Result<Recorded, Error> {
    Ok(Recorded {
        head_facts_read: head_facts(db, key, &slot.repo, pr, &slot.head_sha)?.is_some(),
        admin_allowed: super::admin_grants::allowed(
            db,
            key,
            &slot.repo,
            pr,
            Some(&slot.session),
            now,
        )?,
        renumber_asked_at: renumber_asked_on(db, slot, &slot.head_sha)?,
    })
}

fn still_called(db: &Db, slot: &Slot) -> Result<bool, Error> {
    is_current_call(
        db,
        &slot.workspace,
        slot.slot_no,
        &slot.head_sha,
        slot.called_ts,
    )
}

fn is_current_call(
    db: &Db,
    key: &str,
    slot_no: i64,
    head: &str,
    called_ts: Option<f64>,
) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot WHERE workspace=?1 AND slot_no=?2 AND state='called'
                        AND head_sha=?3 AND called_ts IS ?4)",
        params![key, slot_no, head, called_ts],
        |r| r.get(0),
    )?)
}

async fn land(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    slot_no: i64,
    sequenced: &Sequenced,
    now: f64,
) -> Result<(), Error> {
    let Some(LandInputs {
        slot: t,
        pr,
        ignored,
        covered,
        overridden_checkless,
        updated_this_call,
        head_since,
    }) = read_land_inputs(s, key, slot_no)?
    else {
        return Ok(());
    };
    // Only écluse merges in its repositories: a call made before the repository joined a lane waits for its end, and
    // one whose lane cannot be read is not landed this round.
    let permit = match lanes.of(&s.db, exec, &s.github, key, &t, now).await {
        Ok((lane, _)) if lane.is_ecluse() => {
            return note_step(
                &s.db(),
                &t,
                "écluse lands this repository: this call ends unmerged",
                now,
            );
        }
        Ok((_, permit)) => permit,
        Err(e) => return Err(e),
    };
    let auth = repo_auth(&s.db, exec, &s.github, key, &t.repo).await?;
    // A spent REST quota is waited out with the step saying until when, never asked again and failed.
    let quota_key = crate::github_quota::token_key(&auth);
    let wall = crate::github_quota::wall_now();
    if let Some(reset) =
        auth.ledger()
            .quota
            .spent_until(&quota_key, crate::github_quota::Pool::Core, wall)
    {
        let text = format!(
            "waiting for GitHub's REST quota of {} to reset at {}",
            auth.who(),
            overlord_core::time::hhmm(reset)
        );
        return note_step(&s.db(), &t, &text, now);
    }
    let (view, behind) = read_land_pr(exec, &auth, &t, pr, updated_this_call).await?;
    // A head that moved is the settle's (`adopt_update`, else back to preparing), never merged here.
    if view.head != t.head_sha || view.base != t.base {
        return Ok(());
    }
    permit.verify_read(view.identity.as_ref())?;
    let own = own_checks(&view.rollup);
    let gating = ci_gating(&own, &ignored);
    let ci = Ci {
        red: uncovered(&gating.red, &covered),
        ..gating
    };
    // Only a head whose own checks are green gets this far in `decide`: before that the land waits on them anyway.
    let (missing, no_ci) = if ci.is_red() || !ci.pending.is_empty() {
        (Vec::new(), false)
    } else {
        let checkless = own.is_empty() && !overridden_checkless;
        let (required, no_ci) =
            read_required_checks(exec, &auth, &t.repo, &view.base, checkless).await?;
        (missing_required(&required, &own, &ignored), no_ci)
    };
    let recorded = {
        let db = s.db();
        if !still_called(&db, &t)? {
            return Ok(());
        }
        read_recorded(&db, key, &t, pr, now)?
    };
    let step = decide(&LandFacts {
        view: &view,
        ci: &ci,
        missing_required: &missing,
        checkless: Checkless::of(no_ci, overridden_checkless),
        watched_for: now - head_since,
        behind_by: behind,
        updated_this_call,
        head_facts_read: recorded.head_facts_read,
        admin_allowed: recorded.admin_allowed,
        sequenced,
        renumber_asked_at: recorded.renumber_asked_at,
    });
    match step {
        LandStep::Wait(text) => note_step(&s.db(), &t, &text, now),
        LandStep::Red(checks) => {
            settle(
                &s.db(),
                key,
                &t,
                &Settled::CiRed {
                    head: t.head_sha.clone(),
                    checks,
                },
                now,
            )?;
            Ok(())
        }
        LandStep::SendBack(why) => send_back(s, &t, &why, now).await,
        LandStep::Blocked => blocked(s, &t, now).await,
        LandStep::Update => {
            #[cfg(test)]
            if permit.comparison() {
                return update(s, exec, &t, NativeDispatch { auth, permit }, now).await;
            }
            owner_update_required(s, &t, now).await
        }
        LandStep::Renumber(c) => ask_renumber(s, &t, &view.branch, &c, now).await,
        LandStep::Merge => merge(s, exec, &t, pr, view, NativeDispatch { auth, permit }, now).await,
    }
}

#[derive(Debug)]
struct NativeDispatch {
    auth: GhAuth,
    permit: LegacyPermit,
}

enum NativeWrite {
    #[cfg(test)]
    Update,
    Merge {
        method: MergeMethod,
        message: Option<SquashMessage>,
        observed: Option<PullIdentity>,
    },
}

async fn dispatch_for_call(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    NativeDispatch { auth, permit }: NativeDispatch,
    effect: NativeWrite,
    now: f64,
) -> Result<Option<Result<String, LegacyRefusal>>, Error> {
    let db = Arc::clone(&s.db);
    let exec = Arc::clone(exec);
    let slot = slot.clone();
    tokio::task::spawn_blocking(move || -> Result<_, Error> {
        let Some(pr) = slot.pr else { return Ok(None) };
        let (repo, head) = (slot.repo.as_str(), slot.head_sha.as_str());
        let write = match &effect {
            #[cfg(test)]
            NativeWrite::Update => LegacyWrite::UpdateBranch { repo, pr, head },
            NativeWrite::Merge {
                method, message, ..
            } => LegacyWrite::Land {
                repo,
                pr,
                head,
                method: *method,
                message: message.as_ref(),
            },
        };
        let prepared = write.prepare(&permit, &slot, exec.as_ref(), &auth)?;
        match &effect {
            NativeWrite::Merge { observed, .. } => prepared.verify_read(observed.as_ref())?,
            #[cfg(test)]
            NativeWrite::Update => {}
        }
        // Persist the possible write before releasing the transaction; GitHub I/O holds no DB lock.
        let reservation = {
            let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            db.atomically(|| -> Result<_, Error> {
                if !still_called(&db, &slot)? {
                    return Ok(None);
                }
                Ok(Some(prepared.reserve(&db, &slot, now)?))
            })?
        };
        let Some(reservation) = reservation else {
            return Ok(None);
        };
        let outcome = prepared.dispatch(reservation, exec.as_ref(), &auth);
        Ok(Some(outcome.record(
            &db.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        )?))
    })
    .await
    .map_err(Error::internal)?
}

/// Keep the current deadline and ask the PR owner once, without trying an unsafe update or changing CI policy.
async fn owner_update_required(s: &Swarm, slot: &Slot, now: f64) -> Result<(), Error> {
    let instructions = format!(
        "GitHub has no immutable update-branch operation with the expected PR-head guard. \
         Update your feature branch from `{}`, push, rerun required CI, and record owner review on the new exact head \
         (`merge_update`, `merge_review`).",
        slot.base,
    );
    let first = {
        let db = s.db();
        db.atomically(|| -> Result<bool, Error> {
            if !still_called(&db, slot)? {
                return Ok(false);
            }
            note_step(&db, slot, &instructions, now)?;
            if super::slots::event_logged(
                &db,
                &slot.workspace,
                slot.slot_no,
                UPDATE_REQUIRED,
                &slot.head_sha,
            )? {
                return Ok(false);
            }
            event(
                &db,
                &slot.workspace,
                slot.slot_no,
                now,
                UPDATE_REQUIRED,
                &slot.head_sha,
            )?;
            Ok(true)
        })?
    };
    if first {
        let body = format!(
            "slot {} needs its PR owner to update the branch: {instructions}",
            slot.label()
        );
        if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {}: PR owner not told that an update is needed: {}",
                slot.workspace,
                slot.label(),
                e.message()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
async fn update(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    dispatch: NativeDispatch,
    now: f64,
) -> Result<(), Error> {
    let Some(asked) = dispatch_for_call(s, exec, slot, dispatch, NativeWrite::Update, now).await?
    else {
        return Ok(());
    };
    super::gh_rest::forget_pulls(s.github.ledger(), &slot.repo);
    match asked {
        Ok(_) => {
            let db = s.db();
            let expires = restarted_deadline(&db, slot, now)?;
            let note = format!(
                "landing: bringing {} up to date with {}",
                short(&slot.head_sha),
                slot.base
            );
            db.tx(|_| -> Result<(), Error> {
                if !still_called(&db, slot)?
                    || !change_called(
                        &db,
                        slot,
                        CalledChange::Updated {
                            expires,
                            note: &note,
                        },
                        now,
                    )?
                {
                    return Ok(());
                }
                event(
                    &db,
                    &slot.workspace,
                    slot.slot_no,
                    now,
                    UPDATED,
                    &slot.head_sha,
                )
            })
        }
        Err(LegacyRefusal::Conflict(why)) => {
            send_back(s, slot, &SendBack::Conflict(why), now).await
        }
        Err(LegacyRefusal::Refused(why)) => {
            refused(s, slot, "GitHub", "update its branch", &why, now).await
        }
    }
}

async fn merge(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    pr: i64,
    view: LandView,
    NativeDispatch { auth, permit }: NativeDispatch,
    now: f64,
) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    if let Some(refusal) = super::mass_deletion::gate(
        &s.db,
        exec,
        &s.github,
        key,
        slot,
        Some(&slot.head_sha),
        "cannot merge",
    )
    .await?
    {
        return send_back(s, slot, &SendBack::MassDeletion(refusal), now).await;
    }
    let method = read_repo_now(&s.db, exec, &s.github, key, &slot.repo)
        .await?
        .method;
    let message = if squash_subject_required(&s.db(), key, &slot.repo, method)? {
        let carried = carried_prs(&s.db(), key, &slot.repo, pr)?;
        let mut views = Vec::with_capacity(carried.len());
        for c in carried {
            views.push((
                c,
                read_now(&s.db, exec, &s.github, key, &slot.repo, c).await?,
            ));
        }
        let carried: Vec<MergedPr<'_>> = views.iter().map(|(c, v)| v.merged_as(*c)).collect();
        let own = MergedPr {
            number: pr,
            title: &view.title,
            body: &view.body,
        };
        match squash_message(&own, &carried) {
            Ok(m) => Some(m),
            Err(e) => {
                let why = SendBack::NotConventional(not_conventional(&slot.repo, &e));
                return send_back(s, slot, &why, now).await;
            }
        }
    } else {
        None
    };
    let admin = view.merge_state_status == "BLOCKED";
    let auth = if admin {
        match policy_bypass_auth(&s.db, exec, key).await {
            Ok(bypass) => bypass,
            Err(e) => {
                return refused(
                    s,
                    slot,
                    "overlord",
                    "merge it past its base branch policy",
                    e.message(),
                    now,
                )
                .await;
            }
        }
    } else {
        auth
    };
    let merged_as = auth.who().to_owned();
    let comparison = permit.comparison();
    let Some(asked) = dispatch_for_call(
        s,
        exec,
        slot,
        NativeDispatch { auth, permit },
        NativeWrite::Merge {
            method,
            message,
            observed: view.identity,
        },
        now,
    )
    .await?
    else {
        return Ok(());
    };
    super::gh_rest::forget_pulls(s.github.ledger(), &slot.repo);
    match asked {
        Ok(sha) => {
            let db = s.db();
            note_step(&db, slot, &format!("merged as {}", short(&sha)), now)?;
            if comparison {
                event(&db, key, slot.slot_no, now, MERGED, &sha)?;
            }
            if admin {
                super::admin_grants::record_merge(
                    &db,
                    key,
                    &slot.session,
                    &slot.repo,
                    pr,
                    &merged_as,
                    now,
                )?;
            }
            tracing::info!(
                "overlordd: slots {key}: {} landed {} as {sha}",
                slot.label(),
                slot.name()
            );
            Ok(())
        }
        Err(LegacyRefusal::Conflict(why)) => {
            send_back(s, slot, &SendBack::Conflict(why), now).await
        }
        Err(LegacyRefusal::Refused(why)) if admin => {
            let doing = format!("merge it past its base branch policy as {merged_as}");
            refused(s, slot, "GitHub", &doing, &why, now).await
        }
        Err(LegacyRefusal::Refused(why)) => refused(s, slot, "GitHub", "merge it", &why, now).await,
    }
}

/// Send called `slot` back to its session: `preparing` on its head, its session told what to fix, the orchestrator
/// that it came back. Nothing when the row changed since it was read.
async fn send_back(s: &Swarm, slot: &Slot, why: &SendBack, now: f64) -> Result<(), Error> {
    let reason = why.reason(&slot.base);
    let written = {
        let db = s.db();
        let note = format!("sent back from its land: {reason}");
        db.tx(|_| -> Result<bool, Error> {
            let written = change_called(&db, slot, CalledChange::SendBack { note: &note }, now)?;
            if written {
                event(
                    &db,
                    &slot.workspace,
                    slot.slot_no,
                    now,
                    SENT_BACK,
                    &format!("{} {reason}", slot.head_sha),
                )?;
            }
            Ok(written)
        })?
    };
    if !written {
        return Ok(());
    }
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &why.worker_body(slot)).await
    {
        tracing::warn!(
            "overlordd: slots {}: {}: sent back: its session not told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
    let body = format!(
        "slot {} (`{}`) came back from its land to its session: {reason}. It is preparing until its session fixes it \
         and it is ready again; call it then.",
        slot.label(),
        slot.name()
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: sent back: nobody told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
    Ok(())
}

/// Called `slot`'s merge is blocked by its base's branch policy: back to `ready`, the orchestrator told to raise it.
async fn blocked(s: &Swarm, slot: &Slot, now: f64) -> Result<(), Error> {
    let level = {
        let db = s.db();
        let level = super::admin_grants::level(&db, &slot.workspace)?;
        let note = format!("blocked by {}'s branch policy", slot.base);
        let written = db.tx(|_| -> Result<bool, Error> {
            let written = change_called(&db, slot, CalledChange::Blocked { note: &note }, now)?;
            if written {
                event(
                    &db,
                    &slot.workspace,
                    slot.slot_no,
                    now,
                    BLOCKED,
                    &slot.head_sha,
                )?;
            }
            Ok(written)
        })?;
        if !written {
            return Ok(());
        }
        level
    };
    let body = format!(
        "slot {} (`{}`) is ready again, unmerged: GitHub's branch policy on {} blocks its merge (a required review or \
         check it does not meet), and `merge.admin` (`{level}`) does not let overlord land it past that for {}. Tell \
         the main session (`BLOCKED:`) the slot and its pull request: it lands once the user gives {} that yes \
         (`merge admin ask`) or the policy is met. Call it again then.",
        slot.label(),
        slot.name(),
        slot.base,
        slot.session,
        slot.session
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: blocked: nobody told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
    Ok(())
}

/// `by` (GitHub, or overlord itself) refused what the land asked (`doing`): the slot stays called and the next round
/// asks again; the orchestrator is told once per head and refusal.
async fn refused(
    s: &Swarm,
    slot: &Slot,
    by: &str,
    doing: &str,
    why: &str,
    now: f64,
) -> Result<(), Error> {
    let detail = format!("{} {why}", slot.head_sha);
    let first = {
        let db = s.db();
        note_step(&db, slot, &format!("{by} refused to {doing}: {why}"), now)?;
        let first =
            !super::slots::event_logged(&db, &slot.workspace, slot.slot_no, REFUSED, &detail)?;
        if first {
            event(&db, &slot.workspace, slot.slot_no, now, REFUSED, &detail)?;
        }
        first
    };
    if first {
        let body = format!(
            "slot {} (`{}`): {by} refused to {doing} on {}: {why}. Overlord asks again each round until its call runs \
             out; `merge_revoke` it if it cannot land.",
            slot.label(),
            slot.name(),
            short(&slot.head_sha)
        );
        if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {}: refused: nobody told: {}",
                slot.workspace,
                slot.label(),
                e.message()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn view(mergeable: &str, status: &str) -> LandView {
        LandView {
            identity: None,
            state: PrState::Open,
            head: HEAD.to_owned(),
            base: "main".to_owned(),
            branch: "fix".to_owned(),
            is_draft: false,
            mergeable: mergeable.to_owned(),
            merge_state_status: status.to_owned(),
            rollup: Vec::new(),
            title: "fix: x".to_owned(),
            body: String::new(),
        }
    }

    fn green() -> Ci {
        Ci {
            total: 2,
            ..Ci::default()
        }
    }

    fn facts<'a>(view: &'a LandView, ci: &'a Ci) -> LandFacts<'a> {
        LandFacts {
            view,
            ci,
            missing_required: &[],
            checkless: Checkless::Refused,
            watched_for: 0.0,
            behind_by: Some(0),
            updated_this_call: false,
            head_facts_read: true,
            admin_allowed: false,
            sequenced: &Sequenced::Clear,
            renumber_asked_at: None,
        }
    }

    fn check(name: &str) -> CiCheck {
        CiCheck {
            name: name.to_owned(),
            url: String::new(),
        }
    }

    #[test]
    fn a_stale_check_holds_the_land_waiting_until_the_call_expires_never_red() {
        let v = LandView {
            rollup: serde_json::from_value(serde_json::json!([
                {"name": "pr / rust", "status": "COMPLETED", "conclusion": "STALE"},
                {"name": "pr / web", "status": "COMPLETED", "conclusion": "SUCCESS"}
            ]))
            .unwrap(),
            ..view("MERGEABLE", "CLEAN")
        };
        let ci = ci_gating(&v.rollup, &[]);
        assert_eq!(
            decide(&facts(&v, &ci)),
            LandStep::Wait("waiting for 1 check on aaaaaaa".to_owned())
        );
    }

    #[test]
    fn an_up_to_date_green_clean_head_merges() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        assert_eq!(decide(&facts(&v, &ci)), LandStep::Merge);
    }

    #[test]
    fn a_head_behind_its_base_is_updated_once_per_call_and_again_only_when_github_demands_it() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        let behind = LandFacts {
            behind_by: Some(3),
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&behind), LandStep::Update);
        let after = LandFacts {
            behind_by: None,
            updated_this_call: true,
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&after), LandStep::Merge);
        let strict = view("MERGEABLE", "BEHIND");
        let demanded = LandFacts {
            updated_this_call: true,
            ..facts(&strict, &ci)
        };
        assert_eq!(decide(&demanded), LandStep::Update);
    }

    #[test]
    fn a_conflict_or_a_draft_goes_back_to_the_session_before_anything_else() {
        let ci = Ci {
            red: vec![check("rust")],
            ..green()
        };
        let conflicting = view("CONFLICTING", "DIRTY");
        assert_eq!(
            decide(&LandFacts {
                behind_by: Some(4),
                ..facts(&conflicting, &ci)
            }),
            LandStep::SendBack(SendBack::Conflict(String::new()))
        );
        let draft = LandView {
            is_draft: true,
            ..view("MERGEABLE", "DRAFT")
        };
        assert_eq!(
            decide(&facts(&draft, &ci)),
            LandStep::SendBack(SendBack::Draft)
        );
    }

    #[test]
    fn red_checks_settle_red_and_running_ones_wait() {
        let v = view("MERGEABLE", "UNSTABLE");
        let red = Ci {
            red: vec![check("rust")],
            pending: vec![check("web")],
            total: 2,
        };
        assert_eq!(decide(&facts(&v, &red)), LandStep::Red(vec![check("rust")]));
        let running = Ci {
            pending: vec![check("web"), check("rust")],
            ..green()
        };
        assert_eq!(
            decide(&facts(&v, &running)),
            LandStep::Wait("waiting for 2 checks on aaaaaaa".to_owned())
        );
    }

    #[test]
    fn a_head_with_no_check_waits_for_its_checks_then_goes_back_to_its_session_never_merged() {
        let v = view("MERGEABLE", "CLEAN");
        let none = Ci::default();
        let fresh = LandFacts {
            watched_for: 10.0,
            ..facts(&v, &none)
        };
        assert_eq!(
            decide(&fresh),
            LandStep::Wait("waiting for checks to start on aaaaaaa".to_owned())
        );
        let never = LandFacts {
            watched_for: REQUIRED_CHECKS_MISSING_SECONDS,
            ..facts(&v, &none)
        };
        assert_eq!(decide(&never), LandStep::SendBack(SendBack::NoChecks));
    }

    #[test]
    fn a_head_with_no_check_merges_where_its_repository_runs_no_ci_or_an_override_covers_it() {
        let v = view("MERGEABLE", "CLEAN");
        let none = Ci::default();
        for checkless in [Checkless::NoCi, Checkless::Overridden] {
            let read = LandFacts {
                checkless,
                watched_for: REQUIRED_CHECKS_MISSING_SECONDS,
                ..facts(&v, &none)
            };
            assert_eq!(decide(&read), LandStep::Merge, "{checkless:?}");
        }
    }

    #[test]
    fn unknown_mergeability_and_unread_files_wait() {
        let ci = green();
        let unknown = view("UNKNOWN", "UNKNOWN");
        assert!(matches!(decide(&facts(&unknown, &ci)), LandStep::Wait(_)));
        let v = view("MERGEABLE", "CLEAN");
        let unread = LandFacts {
            head_facts_read: false,
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&unread),
            LandStep::Wait("reading what aaaaaaa changes".to_owned())
        );
    }

    #[test]
    fn a_colliding_sequenced_path_asks_its_renumber_once_before_any_conflict_or_update_then_waits()
    {
        let ci = green();
        let collides = Sequenced::Collides(Collision {
            entry: "db/migrations.rs".to_owned(),
        });
        let conflicting = view("CONFLICTING", "DIRTY");
        let asking = LandFacts {
            behind_by: Some(2),
            sequenced: &collides,
            ..facts(&conflicting, &ci)
        };
        assert_eq!(
            decide(&asking),
            LandStep::Renumber(Collision {
                entry: "db/migrations.rs".to_owned()
            }),
            "never sent back to its session for the conflict the sequenced path makes"
        );
        let asked = LandFacts {
            renumber_asked_at: Some(1.0),
            ..asking
        };
        assert_eq!(
            decide(&asked),
            LandStep::Wait(
                "waiting for the orchestrator to renumber `db/migrations.rs` onto main".to_owned()
            )
        );
    }

    #[test]
    fn an_unread_sequenced_check_waits_once_the_heads_files_are_read() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        let unread = LandFacts {
            sequenced: &Sequenced::Unread,
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&unread),
            LandStep::Wait("reading which sequenced paths aaaaaaa changes".to_owned())
        );
    }

    #[test]
    fn a_check_the_base_requires_that_never_reported_holds_the_land_then_sends_it_back_to_start_its_ci()
     {
        let (v, ci) = (view("MERGEABLE", "BLOCKED"), green());
        let missing = ["ci/woodpecker/pr/unit".to_owned()];
        let fresh = LandFacts {
            missing_required: &missing,
            watched_for: 121.0,
            admin_allowed: true,
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&fresh),
            LandStep::Wait("waiting for 1 check main requires to start on aaaaaaa".to_owned()),
            "never merged, nor taken for a policy block, while a required check has not reported"
        );
        let never = LandFacts {
            watched_for: REQUIRED_CHECKS_MISSING_SECONDS,
            ..fresh
        };
        assert_eq!(
            decide(&never),
            LandStep::SendBack(SendBack::ChecksNeverRan(missing.to_vec()))
        );
    }

    #[test]
    fn a_policy_block_holds_the_land_unless_merge_admin_lets_it_past() {
        let (v, ci) = (view("MERGEABLE", "BLOCKED"), green());
        assert_eq!(decide(&facts(&v, &ci)), LandStep::Blocked);
        let allowed = LandFacts {
            admin_allowed: true,
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&allowed), LandStep::Merge);
    }
}
