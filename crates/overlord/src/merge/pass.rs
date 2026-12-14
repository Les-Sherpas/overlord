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

use super::callable::{HeadRead, tell_callable};
use super::ci::{ci_gating, record_ci, slot_ci, uncovered};
use super::facts::{HeadOf, ensure_head_facts};
use super::followup::act_on_late_verdicts;
use super::gh::{PrView, call_checks, ignored_checks, read_pr};
use super::gh_batch::{RepoAsk, RepoRead, read_repo_prs};
use super::policy::gh_account;
use super::report_pins::{ReportDeps, pin_reports};
use super::sequenced::{SequencedReads, check_slot};
use super::slots::{
    PrNow, ReviewState, Settled, Slot, SlotState, ask_review, live_slots, message_orchestrator,
    orchestrator_name, review_gate, review_state, settle, settlement, slot_of_no, slot_of_pr,
    tell_orchestrator, tell_worker,
};
use super::train::carried_prs;
use super::train_pass::settle_trains;
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::sha::short;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;
use overlord_core::github::{Ci, PrState};

/// The boot loop's `slots` pass.
#[derive(Debug)]
pub struct SlotsPass {
    exec: Arc<dyn Exec>,
    sequenced: SequencedReads,
}

impl SlotsPass {
    pub fn new(exec: Arc<dyn Exec>) -> SlotsPass {
        SlotsPass {
            exec,
            sequenced: SequencedReads::default(),
        }
    }
}

/// The slot's PR as GitHub reads it now, and the account it was read with; `None`, logged, when it cannot be read (the
/// clock still settles a call).
pub(super) async fn pr_now(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
) -> Option<(PrView, Option<String>)> {
    t.pr?;
    let Ok(number) = u64::try_from(t.pr.unwrap_or(0)) else {
        return None;
    };
    let account = match gh_account(&s.db(), &t.workspace, &t.repo) {
        Ok(account) => account,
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
    let who = account.clone();
    let read = tokio::task::spawn_blocking(move || {
        read_pr(reader.as_ref(), &repo, number, who.as_deref())
    })
    .await
    .map_err(Error::internal);
    match read {
        Ok(Ok(view)) => Some((view, account)),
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
/// and never repeated.
async fn tell(s: &Swarm, t: &Slot, settled: &Settled, carried: bool, train: &[i64]) {
    let name = t.name();
    let slot = t.label();
    let notify = s.notify.as_ref();
    let named = slot.clone();
    let orchestrator = |body: String, what: &'static str| async move {
        if let Err(e) = tell_orchestrator(&s.db, notify, t, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {named}: {what}: nobody told: {}",
                t.workspace,
                e.message()
            );
        }
    };
    match settled {
        Settled::Merged { called } => {
            let how = if *called {
                "under its call"
            } else {
                "outside a call"
            };
            let train = if train.is_empty() {
                String::new()
            } else {
                format!(
                    " It carried {}: overlord closes each with \"Merged in #{}\" and closes their tasks.",
                    super::train::pr_list(train),
                    t.pr.unwrap_or(0)
                )
            };
            let body = format!(
                "slot {slot} (`{name}`) merged {how}: its base is free; only a base whose latest finished run is red \
                 holds the next call.{train}"
            );
            orchestrator(body, "merged").await;
        }
        Settled::Closed => {
            let again = if train.is_empty() {
                String::new()
            } else {
                format!(
                    " It carried {}: they are ready again on their own heads.",
                    super::train::pr_list(train)
                )
            };
            let body = format!(
                "slot {slot} (`{name}`)'s pull request was closed unmerged: the slot is cancelled.{again}"
            );
            orchestrator(body, "closed").await;
            for n in train {
                let carried = slot_of_pr(&s.db(), &t.workspace, &t.repo, *n)
                    .ok()
                    .flatten();
                if let Some(carried) = carried.filter(|c| c.state == SlotState::Ready) {
                    let body = format!(
                        "slot {} (`{name}`) was carried by the train `{name}`, which closed unmerged: your slot is \
                         ready again on its own head and merges on its own call.",
                        carried.label()
                    );
                    if let Err(e) = tell_worker(&s.db, notify, &carried, None, &body).await {
                        tracing::warn!(
                            "overlordd: slots {}: {}: dissolved: its session not told: {}",
                            t.workspace,
                            carried.label(),
                            e.message()
                        );
                    }
                }
            }
        }
        Settled::Expired => {
            let who = orchestrator_name(&s.db(), &t.workspace).unwrap_or_else(|e| {
                tracing::info!("overlordd: slots {}: {}", t.workspace, e.message());
                None
            });
            let worker = format!(
                "slot {slot}'s land ran out of time unmerged. Run `merge_status`: once your gate and every check are \
                 green on its head, mark it ready again (`merge_update` with `ready: true`) to be called again; {} if \
                 something holds it.",
                message_orchestrator(who.as_deref())
            );
            if let Err(e) = tell_worker(&s.db, notify, t, None, &worker).await {
                tracing::warn!(
                    "overlordd: slots {}: {slot}: expired: its session not told: {}",
                    t.workspace,
                    e.message()
                );
            }
            let body = format!(
                "slot {slot}'s land ran out of time unmerged ({}): call it again once its session marks it ready, or \
                 call the base's next.",
                t.note.as_deref().unwrap_or("no step recorded")
            );
            orchestrator(body, "expired").await;
        }
        Settled::HeadMoved { from, to } => {
            let then = if carried {
                "the new head changes what the reviewed one did, so its approving verdict stands: its session marks \
                 it ready once its gate is green on it"
            } else {
                "its review is asked again on the new head; its session marks it ready once its gate is green and the \
                 review approves it"
            };
            let body = format!(
                "slot {slot} (`{name}`)'s head moved from {} to {}: {then}.",
                short(from),
                short(to)
            );
            orchestrator(body, "head moved").await;
        }
        // The same commit, now named in full: nothing anyone must act on. A red head's holder hears its red checks as
        // `check-red` task-link notices, with their failed steps, right after (`ci_red::tell_red_checks`).
        Settled::HeadCompleted { .. } | Settled::CiRed { .. } => {}
    }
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
    if let Err(e) = ensure_head_facts(&s.db, exec, key, &head, now).await {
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
        SlotState::Called => super::land::renumbered_head(&db, &t)?,
        _ => false,
    };
    if !asks {
        return Ok(false);
    }
    let gate = review_gate(&db, key, &t.repo)?;
    ask_review(&db, key, &t, gate, now)
}

/// Pin the merged PR's reports, read with its owner's account (the active one when it names none).
async fn pin_merged(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    view: &PrView,
    account: Option<&str>,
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
    pin_reports(
        deps,
        &t.workspace,
        &t.repo,
        pr,
        &view.files,
        sha,
        account,
        now,
    )
    .await;
}

/// Each repository's read of the round (`gh_batch`), by lowercased `owner/name`, with the `gh` account it was read
/// with: the pull requests of the workspace's live slots not riding a train, and the branches of the pending links of
/// every slot with no pull request yet, carried or not. A repository that cannot be read is logged and left out: its
/// slots settle on the clock alone this round.
async fn read_slots(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slots: &[Slot],
) -> Result<BTreeMap<String, (RepoRead, Option<String>)>, Error> {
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
        let account = match gh_account(&s.db(), key, &repo) {
            Ok(account) => account,
            Err(e) => {
                tracing::info!("overlordd: slots {key}: {repo}: {}", e.message());
                continue;
            }
        };
        let reader = Arc::clone(exec);
        let who = account.clone();
        let read = tokio::task::spawn_blocking(move || {
            let ask = RepoAsk {
                prs: &prs,
                open_on: &branches,
                ..RepoAsk::default()
            };
            read_repo_prs(reader.as_ref(), &repo, &ask, who.as_deref())
        })
        .await
        .map_err(Error::internal)?;
        match read {
            Ok(read) => {
                tracing::info!(
                    "overlordd: slots {key}: {lower}: {} pull requests, {} branches read; GitHub cost {}, {} left",
                    read.prs.len(),
                    read.branches.len(),
                    read.cost.map_or_else(|| "?".to_owned(), |c| c.to_string()),
                    read.remaining
                        .map_or_else(|| "?".to_owned(), |r| r.to_string())
                );
                reads.insert(lower, (read, account));
            }
            Err(e) => tracing::info!("overlordd: slots {key}: {lower}: GitHub: {}", e.message()),
        }
    }
    Ok(reads)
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
                let reads = read_slots(s, &self.exec, &key, &slots).await?;
                let mut heads: BTreeMap<i64, HeadRead> = BTreeMap::new();
                let ignored = ignored_checks(&s.db(), &key)?;
                for t in slots {
                    let repo_read = reads.get(&t.repo.to_lowercase());
                    // An ordered slot has no pull request to read: the open one on its pending link's branch attaches
                    // itself, and the next round settles it. A slot a train carried from before its pull request
                    // existed attaches here too: the train's `Carries` line names that pull request only once it has
                    // a slot.
                    if t.pr.is_none() {
                        let c = super::attach::AttachCtx {
                            db: &s.db,
                            exec: &self.exec,
                            notify: s.notify.as_ref(),
                            key: &key,
                            now,
                        };
                        let open_on = |branch: &str| {
                            repo_read
                                .and_then(|(read, _)| read.branches.get(branch).copied().flatten())
                        };
                        match super::attach::attach_found(&c, &t, &open_on).await {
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
                        continue;
                    }
                    // A slot riding a train is the train pass's: its head, its merge and its close settle there.
                    if super::train::carrying_slot(&s.db(), &key, t.slot_no)?.is_some() {
                        continue;
                    }
                    let read = t.pr.and_then(|pr| {
                        repo_read.and_then(|(read, account)| {
                            read.prs
                                .get(&pr)
                                .map(|view| (view.clone(), account.clone()))
                        })
                    });
                    // A slot marked ready over red checks stays ready while those alone are red on that head.
                    let covered = slot_ci(&s.db(), &key, t.slot_no)?
                        .map_or_default(|c| c.covered_on(&t.head_sha).to_vec());
                    let ci_read = read
                        .as_ref()
                        .map(|(view, _)| ci_gating(&view.rollup, &ignored));
                    let ci_now = ci_read.as_ref().map(|ci| Ci {
                        red: uncovered(&ci.red, &covered),
                        ..ci.clone()
                    });
                    let pr = read.as_ref().map(|(view, _)| PrNow {
                        state: view.state,
                        head: Some(view.head.as_str()),
                        ci: ci_now.as_ref(),
                    });
                    // The GitHub view was read against `read_from`: a row that changed meanwhile (a new head, a call,
                    // an extension) is settled next round, against a view read after it.
                    let read_from = t;
                    let Some(t) = slot_of_no(&s.db(), &key, read_from.slot_no)? else {
                        continue;
                    };
                    // Exact: both values are the stored column's, as `settle`'s `updated_ts=?` compares them.
                    if t.updated_ts.to_bits() != read_from.updated_ts.to_bits() {
                        continue;
                    }
                    // The merge commit the land's own update made is the landing head, never a push.
                    let t = match &read {
                        Some((view, _))
                            if t.state == SlotState::Called && view.head != t.head_sha =>
                        {
                            let adopted =
                                match super::land::adopt_update(s, &self.exec, &t, &view.head, now)
                                    .await
                                {
                                    Ok(false) => {
                                        super::land::adopt_renumber(&s.db(), &t, &view.head, now)
                                    }
                                    other => other,
                                };
                            match adopted {
                                Ok(true) => {
                                    let Some(adopted) = slot_of_no(&s.db(), &key, t.slot_no)?
                                    else {
                                        continue;
                                    };
                                    adopted
                                }
                                Ok(false) => t,
                                Err(e) => {
                                    tracing::info!(
                                        "overlordd: slots {key}: {}: adopt its update: {}",
                                        t.label(),
                                        e.message()
                                    );
                                    continue;
                                }
                            }
                        }
                        _ => t,
                    };
                    if let Some((view, _)) = &read {
                        heads.insert(
                            t.slot_no,
                            HeadRead {
                                head: view.head.clone(),
                                checks: call_checks(&view.rollup, &ignored),
                            },
                        );
                        if let Err(e) =
                            record_ci(&s.db(), &key, t.slot_no, &view.head, &view.rollup, now)
                        {
                            tracing::info!(
                                "overlordd: slots {key}: {}: record CI: {}",
                                t.label(),
                                e.message()
                            );
                        }
                    }
                    if let Some(settled) = settlement(&t, pr, now) {
                        let train = match t.pr {
                            Some(pr) => carried_prs(&s.db(), &key, &t.repo, pr)?,
                            None => Vec::new(),
                        };
                        if !settle(&s.db(), &key, &t, &settled, now)? {
                            tracing::info!(
                                "overlordd: slots {key}: {} changed as it settled: next round reads it again",
                                t.label()
                            );
                            continue;
                        }
                        tracing::info!("overlordd: slots {key}: {} {settled:?}", t.label());
                        let carried = if matches!(settled, Settled::HeadMoved { .. }) {
                            read_facts(s, &self.exec, &key, t.slot_no, now).await;
                            carries_verdict(s, &key, t.slot_no)
                        } else {
                            false
                        };
                        tell(s, &t, &settled, carried, &train).await;
                        if matches!(settled, Settled::Expired)
                            && let Err(e) = super::land::dequeue_ended(
                                &s.db,
                                &self.exec,
                                &t,
                                "its call expired",
                                now,
                            )
                            .await
                        {
                            tracing::info!(
                                "overlordd: slots {key}: {}: merge queue: {}",
                                t.label(),
                                e.message()
                            );
                        }
                        if let (Settled::Merged { .. }, Some((view, account))) = (&settled, &read) {
                            if let Some(sha) = view.merge_sha.as_deref()
                                && let Err(e) = crate::store::task_links::record_merge_sha(
                                    &s.db(),
                                    &key,
                                    t.slot_no,
                                    sha,
                                )
                            {
                                tracing::info!(
                                    "overlordd: slots {key}: {}: merge sha: {}",
                                    t.label(),
                                    e.message()
                                );
                            }
                            pin_merged(s, &self.exec, &t, view, account.as_deref(), now).await;
                        }
                    }
                    if let (Some((view, _)), Some(ci)) = (&read, &ci_now)
                        && view.state == PrState::Open
                        && let Err(e) = super::ci_red::tell_red_checks(
                            s, &self.exec, &t, &view.head, &ci.red, now,
                        )
                        .await
                    {
                        tracing::info!(
                            "overlordd: slots {key}: {}: CI red: {}",
                            t.label(),
                            e.message()
                        );
                    }
                    read_facts(s, &self.exec, &key, t.slot_no, now).await;
                    let sequenced =
                        check_slot(s, &self.exec, &mut self.sequenced, &key, t.slot_no, now).await;
                    super::land::land_slot(s, &self.exec, &key, t.slot_no, &sequenced, now).await;
                    match ask_pending_review(s, &key, t.slot_no, now) {
                        Ok(false) => {}
                        // Handed out now, not on the pool's next tick: an idle reviewer starts on it at once.
                        Ok(true) => {
                            if let Err(e) = crate::reviewer::dispatch::dispatch_reviews(
                                &s.db,
                                &key,
                                s.notify.as_ref(),
                                now,
                            )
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
                settle_trains(s, &self.exec, &key, now).await;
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
                tell_callable(s, &key, &heads, now).await;
            }
            Ok(())
        })
    }
}
