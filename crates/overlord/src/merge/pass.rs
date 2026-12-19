//! The boot loop's `slots` pass: each round, each live merge slot settles on what GitHub says of its pull request and
//! on the clock (`slots::settlement`), is recorded (`slots::settle`), and then the sessions that must act are told, best
//! effort: the orchestrator of a base freed (merged, closed), of a call expired and of a head that moved; the slot's
//! session of its call expired. A live slot's head has its changed files read once (`facts`), and a slot waiting on its
//! review has it asked again until it has a verdict, its own or a rebased-over one. A merged pull request's reports pin
//! themselves in the user's Documents (`report_pins`); one merged ahead of its review has its verdict acted on (`followup`).
//! A head that changes a path its repository declares sequenced is checked against its base (`sequenced`). Each check
//! that turns red on a live slot's head tells the orchestrator once (`ci_red`). A called slot is taken one step on its
//! land (`land`): the head its own branch update or the orchestrator's renumber made is adopted before the settle reads
//! it, and the land's step runs after the sequenced check, on what it found. A renumbered head has its review asked
//! while it is called. Last, a slot that became callable tells the orchestrator, and one left uncalled is chased
//! (`callable`).

use std::collections::BTreeMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::state::StateDir;

use super::attach::repo_auth;
use super::callable::{HeadRead, tell_callable};
use super::ci::{ci_gating, record_ci, slot_ci, uncovered};
use super::ecluse::Lanes;
use super::facts::{HeadOf, ensure_head_facts};
use super::followup::act_on_late_verdicts;
use super::gh::{PrView, call_checks, ignored_checks, read_pr};
use super::gh_batch::{RepoAsk, RepoRead, read_repo_prs};
use super::report_pins::{ReportDeps, pin_reports};
use super::sequenced::{Sequenced, SequencedReads, check_slot};
use super::slots::{
    PrNow, ReviewState, Settled, Slot, SlotState, ask_review, live_slots, message_orchestrator,
    review_gate, review_state, settle, settlement, slot_of_no, slot_of_pr, tell_orchestrator,
    tell_worker,
};
use super::train::carried_prs;
use super::train_pass::settle_trains;
use crate::daemon::boot::Pass;
use crate::github_app::daemon::GhAuth;
use crate::rpc::backend::BoxFuture;
use crate::sha::short;
use crate::store::sessions::orchestrator_name;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;
use overlord_core::github::{Ci, PrState};

/// The boot loop's `slots` pass.
#[derive(Debug)]
pub struct SlotsPass {
    exec: Arc<dyn Exec>,
    sequenced: SequencedReads,
    /// This round's lanes ([`super::ecluse::Lanes`]): `.github/ecluse.toml` read once per repository.
    lanes: Lanes,
}

impl SlotsPass {
    pub fn new(exec: Arc<dyn Exec>) -> SlotsPass {
        SlotsPass {
            exec,
            sequenced: SequencedReads::default(),
            lanes: Lanes::default(),
        }
    }
}

/// The slot's PR as GitHub reads it now, and who it was read as; `None`, logged, when it cannot be read (the clock
/// still settles a call).
pub(super) async fn pr_now(s: &Swarm, exec: &Arc<dyn Exec>, t: &Slot) -> Option<(PrView, GhAuth)> {
    t.pr?;
    let Ok(number) = u64::try_from(t.pr.unwrap_or(0)) else {
        return None;
    };
    let auth = match repo_auth(&s.db, exec, &s.github, &t.workspace, &t.repo).await {
        Ok(auth) => auth,
        Err(e) => {
            tracing::info!(
                "overlordd: slots {}: {}: {}",
                t.workspace,
                t.name(),
                e.message()
            );
            return None;
        }
    };
    let reader = Arc::clone(exec);
    let repo = t.repo.clone();
    let read_auth = auth.clone();
    let read =
        tokio::task::spawn_blocking(move || read_pr(reader.as_ref(), &repo, number, &read_auth))
            .await
            .map_err(Error::internal);
    match read {
        Ok(Ok(view)) => Some((view, auth)),
        Ok(Err(e)) => {
            tracing::info!(
                "overlordd: slots {}: {}: GitHub: {}",
                t.workspace,
                t.name(),
                e.message()
            );
            None
        }
        Err(e) => {
            tracing::info!(
                "overlordd: slots {}: {}: read task: {}",
                t.workspace,
                t.name(),
                e.message()
            );
            None
        }
    }
}

/// Who hears a settle, once it is recorded: each notice is best effort (logged when it fails), so a settle is told once
/// and never repeated. `carried`: the moved head is a carried one ([`head_moved_body`]); `train`: the pull requests
/// the settled slot carried.
async fn tell(s: &Swarm, slot: &Slot, settled: &Settled, carried: bool, train: &[i64]) {
    match settled {
        Settled::Merged { called } => {
            tell_orchestrator_logged(s, slot, &merged_body(slot, *called, train), "merged").await;
        }
        Settled::Closed => {
            tell_orchestrator_logged(s, slot, &closed_body(slot, train), "closed").await;
            tell_dissolved(s, slot, train).await;
        }
        Settled::Expired => tell_expired(s, slot).await,
        Settled::HeadMoved { from, to } => {
            let body = head_moved_body(slot, from, to, carried);
            tell_orchestrator_logged(s, slot, &body, "head moved").await;
        }
        // The same commit, now named in full: nothing anyone must act on. A red head's holder hears its red checks as
        // `check-red` task-link notices, with their failed steps, right after (`ci_red::tell_red_checks`).
        Settled::HeadCompleted { .. } | Settled::CiRed { .. } => {}
    }
}

/// Tell the orchestrator `body` about `slot`, logging `what` when nobody took it.
async fn tell_orchestrator_logged(s: &Swarm, slot: &Slot, body: &str, what: &str) {
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: {what}: nobody told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
}

/// The orchestrator's notice of a merged slot, `called` when it merged under its call.
fn merged_body(slot: &Slot, called: bool, train: &[i64]) -> String {
    let how = if called {
        "under its call"
    } else {
        "outside a call"
    };
    let carried_note = if train.is_empty() {
        String::new()
    } else {
        format!(
            " It carried {}: overlord closes each with \"Merged in #{}\" and closes their tasks.",
            super::train::pr_list(train),
            slot.pr.unwrap_or(0)
        )
    };
    format!(
        "slot {} (`{}`) merged {how}: its base is free; only a base whose latest finished run is red holds the next \
         call.{carried_note}",
        slot.label(),
        slot.name()
    )
}

/// The orchestrator's notice of a slot whose pull request closed unmerged.
fn closed_body(slot: &Slot, train: &[i64]) -> String {
    let again = if train.is_empty() {
        String::new()
    } else {
        format!(
            " It carried {}: they are ready again on their own heads.",
            super::train::pr_list(train)
        )
    };
    format!(
        "slot {} (`{}`)'s pull request was closed unmerged: the slot is cancelled.{again}",
        slot.label(),
        slot.name()
    )
}

/// Tell the session of each slot `slot`'s closed train carried, and that is ready again, that it merges on its own.
async fn tell_dissolved(s: &Swarm, slot: &Slot, train: &[i64]) {
    let name = slot.name();
    for n in train {
        let carried_slot = slot_of_pr(&s.db(), &slot.workspace, &slot.repo, *n)
            .ok()
            .flatten();
        let Some(carried_slot) = carried_slot.filter(|c| c.state == SlotState::Ready) else {
            continue;
        };
        let body = format!(
            "slot {} (`{name}`) was carried by the train `{name}`, which closed unmerged: your slot is ready again on \
             its own head and merges on its own call.",
            carried_slot.label()
        );
        if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), &carried_slot, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {}: dissolved: its session not told: {}",
                slot.workspace,
                carried_slot.label(),
                e.message()
            );
        }
    }
}

/// Tell `slot`'s session, then the orchestrator, that its land ran out of time.
async fn tell_expired(s: &Swarm, slot: &Slot) {
    let label = slot.label();
    let who = orchestrator_name(&s.db(), &slot.workspace).unwrap_or_else(|e| {
        tracing::info!("overlordd: slots {}: {}", slot.workspace, e.message());
        None
    });
    let worker = format!(
        "slot {label}'s land ran out of time unmerged. Run `merge_status`: once your gate and every check are green on \
         its head, mark it ready again (`merge_update` with `ready: true`) to be called again; {} if something holds \
         it.",
        message_orchestrator(who.as_deref())
    );
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &worker).await {
        tracing::warn!(
            "overlordd: slots {}: {label}: expired: its session not told: {}",
            slot.workspace,
            e.message()
        );
    }
    let body = format!(
        "slot {label}'s land ran out of time unmerged ({}): call it again once its session marks it ready, or call the \
         base's next.",
        slot.note.as_deref().unwrap_or("no step recorded")
    );
    tell_orchestrator_logged(s, slot, &body, "expired").await;
}

/// The orchestrator's notice of a head that moved from `from` to `to`; `carried`: its approving verdict stands.
fn head_moved_body(slot: &Slot, from: &str, to: &str, carried: bool) -> String {
    let then = if carried {
        "the new head keeps what the reviewed one did, so its approving verdict stands: overlord marks it ready once \
         every check on it is green"
    } else {
        "its review is asked again on the new head; overlord marks it ready once every check on it is green and the \
         review approves it"
    };
    format!(
        "slot {} (`{}`)'s head moved from {} to {}: {then}.",
        slot.label(),
        slot.name(),
        short(from),
        short(to)
    )
}

/// Read what the slot's current head changes, once; logged when GitHub cannot say (the next round tries again).
async fn read_facts(s: &Swarm, exec: &Arc<dyn Exec>, key: &str, slot_no: i64, now: f64) {
    let Ok(Some(t)) = slot_of_no(&s.db(), key, slot_no) else {
        return;
    };
    let Some(pr) = t.pr else {
        return;
    };
    if !t.state.is_live() {
        return;
    }
    let head = HeadOf {
        repo: &t.repo,
        pr,
        base: &t.base,
        sha: &t.head_sha,
    };
    if let Err(e) = ensure_head_facts(&s.db, exec, &s.github, key, &head, now).await {
        tracing::info!(
            "overlordd: slots {key}: {}: head facts: {}",
            t.label(),
            e.message()
        );
    }
}

/// Whether the slot's head has an approving verdict, its own or one carried over a rebase.
fn carries_verdict(s: &Swarm, key: &str, slot_no: i64) -> bool {
    let db = s.db();
    let Ok(Some(t)) = slot_of_no(&db, key, slot_no) else {
        return false;
    };
    review_gate(&db, key, &t.repo)
        .and_then(|gate| review_state(&db, key, &t, gate))
        .is_ok_and(|state| state == ReviewState::Approved)
}

/// Ask the review of a slot's head when none is asked yet: a head that moved, an ask that failed, or an attach that
/// raced the pool. True when a request was made.
fn ask_pending_review(s: &Swarm, key: &str, slot_no: i64, now: f64) -> Result<bool, Error> {
    let db = s.db();
    let Some(t) = slot_of_no(&db, key, slot_no)? else {
        return Ok(false);
    };
    let asks = match t.state {
        SlotState::Preparing | SlotState::Ready => true,
        SlotState::Called => super::renumber::renumbered_head(&db, &t)?,
        _ => false,
    };
    if !asks {
        return Ok(false);
    }
    let gate = review_gate(&db, key, &t.repo)?;
    ask_review(&db, key, &t, gate, now)
}

/// Pin the merged PR's reports, read as `auth`.
async fn pin_merged(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    view: &PrView,
    auth: &GhAuth,
    now: f64,
) {
    let (Some(sha), Some(pr)) = (view.merge_sha.as_deref(), t.pr) else {
        tracing::info!(
            "report pins: {}: no merge commit or pull request to read it with",
            t.label()
        );
        return;
    };
    let docs_root = match StateDir::resolve(&s.env) {
        Ok(dir) => dir.path().join("docs"),
        Err(e) => {
            tracing::info!("report pins: {}: {}", t.label(), e.message());
            return;
        }
    };
    let deps = ReportDeps {
        db: &s.db,
        exec,
        docs_root: &docs_root,
    };
    pin_reports(deps, &t.workspace, &t.repo, pr, &view.files, sha, auth, now).await;
}

/// Each repository's read of the round (`gh_batch`), by lowercased `owner/name`, with who it was read as: the pull
/// requests of the workspace's live slots not riding a train, and the branches of the pending links of
/// every slot with no pull request yet, carried or not. A repository that cannot be read is logged and left out: its
/// slots settle on the clock alone this round.
async fn read_slots(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slots: &[Slot],
) -> Result<BTreeMap<String, (RepoRead, GhAuth)>, Error> {
    let mut asked: BTreeMap<String, (String, Vec<i64>, Vec<String>)> = BTreeMap::new();
    for t in slots {
        if t.pr.is_some() && super::train::carrying_slot(&s.db(), key, t.slot_no)?.is_some() {
            continue;
        }
        let wanted = match t.pr {
            Some(pr) => (Some(pr), None),
            None => (
                None,
                crate::store::task_links::pending_of_slot(&s.db(), key, t.slot_no)?
                    .map(|p| p.branch),
            ),
        };
        let entry = asked
            .entry(t.repo.to_lowercase())
            .or_insert_with(|| (t.repo.clone(), Vec::new(), Vec::new()));
        entry.1.extend(wanted.0);
        entry.2.extend(wanted.1);
    }
    let mut reads = BTreeMap::new();
    for (lower, (repo, mut prs, mut branches)) in asked {
        prs.sort_unstable();
        prs.dedup();
        branches.sort_unstable();
        branches.dedup();
        let auth = match repo_auth(&s.db, exec, &s.github, key, &repo).await {
            Ok(auth) => auth,
            Err(e) => {
                tracing::info!("overlordd: slots {key}: {repo}: {}", e.message());
                continue;
            }
        };
        let reader = Arc::clone(exec);
        let read_auth = auth.clone();
        let read = tokio::task::spawn_blocking(move || {
            let ask = RepoAsk {
                prs: &prs,
                open_on: &branches,
                ..RepoAsk::default()
            };
            read_repo_prs(reader.as_ref(), &repo, &ask, &read_auth)
        })
        .await
        .map_err(Error::internal)?;
        match read {
            Ok(read) => {
                tracing::info!(
                    "overlordd: slots {key}: {lower}: {} pull requests, {} branches read; GitHub REST {} left",
                    read.prs.len(),
                    read.branches.len(),
                    read.remaining
                        .map_or_else(|| "?".to_owned(), |r| r.to_string())
                );
                reads.insert(lower, (read, auth));
            }
            Err(e) => tracing::info!("overlordd: slots {key}: {lower}: GitHub: {}", e.message()),
        }
    }
    Ok(reads)
}

/// What one workspace's round read for all its slots: each repository's read with who it was read as ([`GhAuth`]),
/// by lowercased `owner/name` ([`read_slots`]), and the checks the workspace ignores.
struct RoundReads {
    repos: BTreeMap<String, (RepoRead, GhAuth)>,
    ignored: Vec<String>,
}

impl SlotsPass {
    /// One live slot of workspace `key`'s round. An ordered slot attaches its pull request; a slot riding a train is
    /// the train pass's; any other is settled on its read and told, then checked, landed and asked its review. Its head
    /// as read joins `heads`, which the round's callable check reads.
    async fn run_slot(
        &mut self,
        s: &Swarm,
        key: &str,
        t: Slot,
        round: &RoundReads,
        heads: &mut BTreeMap<i64, HeadRead>,
        now: f64,
    ) -> Result<(), Error> {
        let repo_read = round.repos.get(&t.repo.to_lowercase());
        // An ordered slot has no pull request to read: the open one on its pending link's branch attaches itself, and
        // the next round settles it. A slot a train carried from before its pull request existed attaches here too:
        // the train's `Carries` line names that pull request only once it has a slot.
        if t.pr.is_none() {
            attach_ordered(s, &self.exec, key, &t, repo_read, now).await;
            return Ok(());
        }
        // A slot riding a train is the train pass's: its head, its merge and its close settle there.
        if super::train::carrying_slot(&s.db(), key, t.slot_no)?.is_some() {
            return Ok(());
        }
        let read = t.pr.and_then(|pr| {
            repo_read
                .and_then(|(read, auth)| read.prs.get(&pr).map(|view| (view.clone(), auth.clone())))
        });
        let view = read.as_ref().map(|(view, _)| view);
        let ci_now = gating_ci_now(s, key, &t, view, &round.ignored)?;
        let pr = view.map(|view| PrNow {
            state: view.state,
            head: Some(view.head.as_str()),
            ci: ci_now.as_ref(),
        });
        let Some(t) = fresh_slot(s, &self.exec, key, t, view, now).await? else {
            return Ok(());
        };
        if let Some(view) = view {
            heads.insert(
                t.slot_no,
                HeadRead {
                    head: view.head.clone(),
                    branch: view.branch.clone(),
                    checks: call_checks(&view.rollup, &round.ignored),
                    rollup: view.rollup.clone(),
                    ignored: round.ignored.clone(),
                    sequenced: Sequenced::Unread,
                },
            );
            if let Err(e) = record_ci(&s.db(), key, t.slot_no, &view.head, &view.rollup, now) {
                tracing::info!(
                    "overlordd: slots {key}: {}: record CI: {}",
                    t.label(),
                    e.message()
                );
            }
        }
        if let Some(settled) = settlement(&t, pr, now)
            && !settle_and_tell(s, &self.exec, key, &t, &settled, read.as_ref(), now).await?
        {
            return Ok(());
        }
        if let (Some(view), Some(ci)) = (view, &ci_now)
            && view.state == PrState::Open
            && let Err(e) =
                super::ci_red::tell_red_checks(s, &self.exec, &t, &view.head, &ci.red, now).await
        {
            tracing::info!(
                "overlordd: slots {key}: {}: CI red: {}",
                t.label(),
                e.message()
            );
        }
        let sequenced = self.check_and_land(s, key, &t, now).await;
        if let Some(read) = heads.get_mut(&t.slot_no) {
            read.sequenced = sequenced;
        }
        if let Some(view) = view {
            super::auto_ready::ready_if_gate_passes(
                s,
                &self.exec,
                &mut self.lanes,
                key,
                t.slot_no,
                view,
                &round.ignored,
                now,
            )
            .await;
        }
        Ok(())
    }

    /// A settled-and-still-live slot's step after its settle: read what its head changes, check its sequenced paths,
    /// take its land one step and ask its review. What the sequenced check found, for the round's callable check.
    async fn check_and_land(&mut self, s: &Swarm, key: &str, t: &Slot, now: f64) -> Sequenced {
        read_facts(s, &self.exec, key, t.slot_no, now).await;
        let sequenced = check_slot(s, &self.exec, &mut self.sequenced, key, t.slot_no, now).await;
        super::land::land_slot(
            s,
            &self.exec,
            &mut self.lanes,
            key,
            t.slot_no,
            &sequenced,
            now,
        )
        .await;
        ask_review_now(s, key, t, now).await;
        sequenced
    }
}

/// The gating checks of slot `t`'s pull request as the round read it (`view`), the red ones an override on its head
/// covers left out: a slot marked ready over red checks stays ready while those alone are red on that head. `None`
/// when the round did not read it.
fn gating_ci_now(
    s: &Swarm,
    key: &str,
    t: &Slot,
    view: Option<&PrView>,
    ignored: &[String],
) -> Result<Option<Ci>, Error> {
    let covered =
        slot_ci(&s.db(), key, t.slot_no)?.map_or_default(|c| c.covered_on(&t.head_sha).to_vec());
    Ok(view.map(|view| {
        let ci = ci_gating(&view.rollup, ignored);
        Ci {
            red: uncovered(&ci.red, &covered),
            ..ci
        }
    }))
}

/// Slot `read_from` as it is now, to settle against `view`: `None` when it is gone or its row changed since the round
/// read it (a new head, a call, an extension: settled next round, against a view read after it), else with its landing
/// head adopted ([`adopt_landing_head`]).
async fn fresh_slot(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    read_from: Slot,
    view: Option<&PrView>,
    now: f64,
) -> Result<Option<Slot>, Error> {
    let Some(t) = slot_of_no(&s.db(), key, read_from.slot_no)? else {
        return Ok(None);
    };
    // Exact: both values are the stored column's, as `settle`'s `updated_ts=?` compares them.
    if t.updated_ts.to_bits() != read_from.updated_ts.to_bits() {
        return Ok(None);
    }
    adopt_landing_head(s, exec, key, t, view, now).await
}

/// Attaches ordered slot `t` to the open pull request its round's read finds on its pending link's branch, if any;
/// a failure is logged.
async fn attach_ordered(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    t: &Slot,
    repo_read: Option<&(RepoRead, GhAuth)>,
    now: f64,
) {
    let c = super::attach::AttachCtx {
        db: &s.db,
        exec,
        github: &s.github,
        notify: s.notify.as_ref(),
        key,
        now,
    };
    let open_on =
        |branch: &str| repo_read.and_then(|(read, _)| read.branches.get(branch).copied().flatten());
    match super::attach::attach_found(&c, t, &open_on).await {
        Ok(Some(attached)) => {
            tracing::info!(
                "overlordd: slots {key}: {} attached {}",
                attached.label(),
                attached.name()
            );
        }
        Ok(None) => {}
        Err(e) => tracing::info!(
            "overlordd: slots {key}: {}: attach: {}",
            t.label(),
            e.message()
        ),
    }
}

/// Slot `t` as the settle reads it: a called slot whose read head is the merge commit its land's own update made (or
/// the orchestrator's renumber), or a ready one whose read head is the orchestrator's renumber before écluse's label,
/// has that head adopted first, since it is the landing head, never a push. `None` when
/// the adopted slot is gone or the adoption failed (logged): the round leaves the slot.
async fn adopt_landing_head(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    t: Slot,
    view: Option<&PrView>,
    now: f64,
) -> Result<Option<Slot>, Error> {
    let Some(view) = view.filter(|view| {
        matches!(t.state, SlotState::Called | SlotState::Ready) && view.head != t.head_sha
    }) else {
        return Ok(Some(t));
    };
    let adopted = match super::land::adopt_update(s, exec, &t, &view.head, now).await {
        Ok(false) => super::renumber::adopt_renumber(&s.db(), &t, &view.head, now),
        other => other,
    };
    match adopted {
        Ok(true) => slot_of_no(&s.db(), key, t.slot_no),
        Ok(false) => Ok(Some(t)),
        Err(e) => {
            tracing::info!(
                "overlordd: slots {key}: {}: adopt its update: {}",
                t.label(),
                e.message()
            );
            Ok(None)
        }
    }
}

/// Records slot `t`'s settlement and tells whom it concerns: a moved head has its facts read and says whether its
/// verdict carries over; a merged pull request records its merge commit and pins its reports. False, logged, when the
/// row changed as it settled: the next round reads it again.
async fn settle_and_tell(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    t: &Slot,
    settled: &Settled,
    read: Option<&(PrView, GhAuth)>,
    now: f64,
) -> Result<bool, Error> {
    let train = match t.pr {
        Some(pr) => carried_prs(&s.db(), key, &t.repo, pr)?,
        None => Vec::new(),
    };
    if !settle(&s.db(), key, t, settled, now)? {
        tracing::info!(
            "overlordd: slots {key}: {} changed as it settled: next round reads it again",
            t.label()
        );
        return Ok(false);
    }
    tracing::info!("overlordd: slots {key}: {} {settled:?}", t.label());
    let carried = if matches!(settled, Settled::HeadMoved { .. }) {
        read_facts(s, exec, key, t.slot_no, now).await;
        carries_verdict(s, key, t.slot_no)
    } else {
        false
    };
    tell(s, t, settled, carried, &train).await;
    if let (Settled::Merged { .. }, Some((view, auth))) = (settled, read) {
        if let Some(sha) = view.merge_sha.as_deref()
            && let Err(e) = crate::store::task_links::record_merge_sha(&s.db(), key, t.slot_no, sha)
        {
            tracing::info!(
                "overlordd: slots {key}: {}: merge sha: {}",
                t.label(),
                e.message()
            );
        }
        pin_merged(s, exec, t, view, auth, now).await;
    }
    Ok(true)
}

/// Asks slot `t`'s pending review again; one asked now is handed out at once, not on the pool's next tick, so an idle
/// reviewer starts on it. Failures are logged.
async fn ask_review_now(s: &Swarm, key: &str, t: &Slot, now: f64) {
    match ask_pending_review(s, key, t.slot_no, now) {
        Ok(false) => {}
        Ok(true) => {
            if let Err(e) =
                crate::reviewer::dispatch::dispatch_reviews(&s.db, key, s.notify.as_ref(), now)
                    .await
            {
                tracing::info!(
                    "overlordd: slots {key}: {}: review dispatch: {}",
                    t.label(),
                    e.message()
                );
            }
        }
        Err(e) => tracing::info!(
            "overlordd: slots {key}: {}: review ask: {}",
            t.label(),
            e.message()
        ),
    }
}

impl Pass for SlotsPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let now = s.now();
            let keys: Vec<String> = list_workspaces(&s.db())?
                .into_iter()
                .map(|w| w.key)
                .collect();
            for key in keys {
                let slots = live_slots(&s.db(), &key)?;
                let queue_builds = super::ecluse::queue_builds_watched(&s.db(), &key, now)?;
                let round = RoundReads {
                    repos: read_slots(s, &self.exec, &key, &slots).await?,
                    ignored: ignored_checks(&s.db(), &key)?,
                };
                let mut heads: BTreeMap<i64, HeadRead> = BTreeMap::new();
                // Each repository's lane is read once per round: a file added or removed takes effect the next one.
                self.lanes = Lanes::default();
                for t in slots {
                    self.run_slot(s, &key, t, &round, &mut heads, now).await?;
                }
                settle_trains(s, &self.exec, &key, now).await;
                if queue_builds {
                    super::ecluse::record_queue_builds(s, &key, now).await;
                }
                if let Err(e) = super::link_notice::tell_settled(s, &key, now).await {
                    tracing::info!("overlordd: slots {key}: task links: {}", e.message());
                }
                if let Err(e) = super::post_merge::watch_post_merge(s, &self.exec, &key, now).await
                {
                    tracing::info!("overlordd: slots {key}: post-merge CI: {}", e.message());
                }
                if let Err(e) = act_on_late_verdicts(s, &self.exec, &key, now).await {
                    tracing::info!("overlordd: slots {key}: late verdicts: {}", e.message());
                }
                tell_callable(s, &self.exec, &mut self.lanes, &key, &heads, now).await;
            }
            let quota = &s.github.ledger().quota;
            if let Err(e) =
                crate::github_quota::publish(&s.db(), quota, crate::github_quota::wall_now())
            {
                tracing::info!("overlordd: slots: GitHub quota alert: {}", e.message());
            }
            Ok(())
        })
    }
}
