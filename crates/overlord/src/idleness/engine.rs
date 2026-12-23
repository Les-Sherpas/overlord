//! The engine: one pass, `blockers`, that keeps the Blockers cards and task links true (spec "Named 2c cases", "What
//! Overlord does per group"). Each round, per workspace:
//!
//! 1. a closed ticket's open cards end (`ticket-closed`) and its links resolve, and nobody is woken; so do the cards of a
//!    ticket whose session is retired or gone, and the rule cards such a session raised (`session-retired`);
//! 2. Overlord opens the D3 cards its own `waiting_on` derives (`wait-pr-checks-done`, `wait-pr-merged`);
//! 3. every open built-in `wait` card is decided from facts ([`decide`]); ending one also queues its holder's wake;
//! 4. every due probe card runs its probe ([`super::probes`]);
//! 5. every link whose target ticket closed resolves, and its waiter is woken.
//!
//! Slice W of docs/plans/2026-12-17-agent-idleness.md owns this file.

use std::collections::HashMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{PrChecks, PrState};
use overlord_core::state::iso;

use super::readers::Ship;
use crate::ci_main::github::RunRef;
use crate::conditions::watch::{self, Condition, Review};
use crate::config::stored::{LOCAL_JOBS_BOUND_MINUTES, LOCAL_JOBS_BOUND_SETTING};
use crate::config::stored::{
    PROBE_BROKEN_RUNS, PROBE_BROKEN_RUNS_SETTING, PROBE_TIMEOUT_SECONDS, PROBE_TIMEOUT_SETTING,
};
use crate::daemon::boot::Pass;
use crate::idleness::cases::{Case, parse_datetime, parse_window};
use crate::idleness::local_jobs::{self, JobsVerdict, LocalJobs};
use crate::idleness::probes::ProbeRun;
use crate::idleness::readers::{self, ChecksVerdict, RunStatus};
use crate::idleness::records::{
    WaitSettlement, attached_ci_scope, attached_ci_wait_superseded, covered, open_broken,
    settle_wait,
};
use crate::idleness::wake;
use crate::merge::attach::repo_auth;
use crate::node::link::Links;
use crate::node::offline::ParkReason;
use crate::notice::{Notice, OVERLORD, UNTRUSTED_NOTE, tell, untrusted};
use crate::rpc::backend::BoxFuture;
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker, WaitGeneration};
use crate::store::sessions::main_name;
use crate::store::sessions::{find_session, no_record};
use crate::store::stored::stored_int;
use crate::store::stored::stored_minutes;
use crate::store::task_deps;
use crate::store::task_link_checks::checks_of;
use crate::store::task_links::{LinkState, links_of, primary_pr};
use crate::store::tickets::{self, Ticket, record_of};
use crate::store::tokens::{issue_condition_token, revoke_token};
use crate::swarm::Swarm;
use crate::swarm::waiting_on::{WaitingKind, slot_checks_running, waiting_on};
use rusqlite::params;

/// Where a merge slot stands, for `wait-pr-merged`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeFact {
    /// Not merged yet: preparing, called, busy, or waiting for the call.
    Pending,
    /// Its slot needs an owner review of its attached head, not a wait on Overlord.
    ReviewMissing(String),
    /// Every pull request of the ticket merged.
    Merged,
    /// The slot's call ran out.
    Expired,
    /// Its pull request closed unmerged: the merge can no longer happen.
    Closed,
}

/// The first overlord release that contains a commit, as GitHub answers (`overlord-live` cards).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FirstRelease {
    /// That release's tag: `v1.4.0`.
    Tag(String),
    /// No release contains it yet.
    NoneYet,
    /// GitHub could not say.
    #[default]
    Unknown,
}

/// How long a card's networked read stands before it is read again: GitHub has no push to overlordd, so a card whose
/// condition only GitHub knows (a run, a pull request no slot of this workspace holds) looks again every minute, over
/// REST's `ETags`. What the store already knows (a slot or link that settled) is read every round, with no wait.
pub(crate) const NETWORK_TTL_SECONDS: f64 = 60.0;

/// The state of pull request `url` when the store already knows it settled (a link `merged` or `closed`, the merge
/// slot's settle): no GitHub read needed.
fn settled_in_store(
    db: &overlord_db::Db,
    key: &str,
    url: &str,
) -> Result<Option<(PrState, Option<String>)>, Error> {
    use rusqlite::OptionalExtension as _;
    let Some((repo, n)) = pr_ref(url) else {
        return Ok(None);
    };
    let row: Option<(String, Option<String>)> = db
        .conn()
        .query_row(
            "SELECT state, merge_sha FROM task_links
             WHERE workspace=?1 AND lower(repo)=?2 AND pr=?3 AND state IN ('merged','closed')",
            params![key, repo.to_lowercase(), n],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map(|(state, sha)| {
        if state == "merged" {
            (PrState::Merged, sha)
        } else {
            (PrState::Closed, None)
        }
    }))
}

/// What [`decide`] reads: the facts one card's case needs, already read. A field a case does not use stays `None`; a
/// fact that could not be read stays `None` too, and the card holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaseFacts {
    /// The held ticket.
    pub slug: String,
    /// The card's `target`.
    pub target: Option<String>,
    /// The card's pull request link as the store holds it (`pr-checks-done`).
    pub link: Option<LinkState>,
    /// The checks of the pull request head (`pr-checks-done`) or of the merge commit (`trunk-checks-done`).
    pub checks: Option<ChecksVerdict>,
    /// The Actions run (`run-done`).
    pub run: Option<RunStatus>,
    pub merge: Option<MergeFact>,
    /// The outside pull request's state and merge commit (`outside-pr-merged`).
    pub pr: Option<(PrState, Option<String>)>,
    pub node_online: Option<bool>,
    /// The commit runs where it ships (`overlord-live`).
    pub live: Option<bool>,
    /// What the holder's omp child runs of its own (`local-jobs-done`).
    pub local_jobs: Option<LocalJobs>,
    /// The card's detail: what a `local-jobs-done` card last saw running.
    pub detail: Option<String>,
    /// When a `timeout` card's delay elapses: its `next_ts`.
    pub due: Option<f64>,
}

/// What a decision says about a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Holds,
    /// The wait is over: the outcome word, and what to tell the holder beside it.
    Ended(String, Option<String>),
}

fn ended(outcome: &str) -> Settled {
    Settled::Ended(outcome.to_owned(), None)
}

fn ended_with(outcome: &str, detail: String) -> Settled {
    Settled::Ended(outcome.to_owned(), Some(detail))
}

/// `https://github.com/o/r/pull/7` as `o/r#7`.
pub(crate) fn pr_label(url: &str) -> String {
    url.strip_prefix("https://github.com/")
        .and_then(|rest| {
            let (repo, n) = rest.split_once("/pull/")?;
            Some(format!("{repo}#{n}"))
        })
        .unwrap_or_else(|| url.to_owned())
}

fn verdict(checks: Option<&ChecksVerdict>) -> Settled {
    match checks {
        Some(ChecksVerdict::Passed) => ended("passed"),
        Some(ChecksVerdict::Failed(name)) => ended_with("failed", name.clone()),
        Some(ChecksVerdict::Pending) | None => Settled::Holds,
    }
}

/// Whether `case` ends: pure over the facts already read, so each case and outcome is a unit test.
pub fn decide(case: &Case, facts: &CaseFacts, now: f64) -> Settled {
    match case {
        Case::PrChecksDone => match facts.link {
            Some(LinkState::Merged) => ended("merged"),
            Some(LinkState::Closed) => ended("closed"),
            _ => verdict(facts.checks.as_ref()),
        },
        Case::TrunkChecksDone => verdict(facts.checks.as_ref()),
        Case::RunDone => match &facts.run {
            Some(RunStatus::Passed) => ended("passed"),
            Some(RunStatus::Failed(why)) => ended_with("failed", why.clone()),
            Some(RunStatus::Running) | None => Settled::Holds,
        },
        Case::PrMerged => match &facts.merge {
            Some(MergeFact::Merged) => ended("merged"),
            Some(MergeFact::Expired) => ended("expired"),
            Some(MergeFact::Closed) => ended_with(
                "cant-hold",
                "its pull request was closed without merging: the merge this card waited for cannot happen".to_owned(),
            ),
            Some(MergeFact::ReviewMissing(reason)) => {
                let ci = if matches!(facts.checks, Some(ChecksVerdict::Pending)) {
                    ". CI is still running; use a `pr-checks-done` wait for that separately."
                } else {
                    ""
                };
                ended_with(
                    "cant-hold",
                    format!(
                        "its slot needs review: {reason}; it waits on its holder, not on overlord{ci}"
                    ),
                )
            }
            Some(MergeFact::Pending) | None => Settled::Holds,
        },
        Case::OutsidePrMerged => {
            let label = facts.target.as_deref().map_or_else(String::new, pr_label);
            match &facts.pr {
                Some((PrState::Merged, sha)) => {
                    let sha7 = sha.as_deref().map_or("", crate::sha::short);
                    ended_with("merged", format!("{label} merged ({sha7})"))
                }
                Some((PrState::Closed, _)) => {
                    ended_with("closed", format!("{label} closed without merge"))
                }
                Some((PrState::Open, _)) | None => Settled::Holds,
            }
        }
        Case::OverlordLive => match facts.live {
            Some(true) => ended("live"),
            _ => Settled::Holds,
        },
        Case::NodeOnline => match facts.node_online {
            Some(true) => ended("online"),
            _ => Settled::Holds,
        },
        Case::DatetimeReached => match facts.target.as_deref().map(parse_datetime) {
            Some(Ok(at)) if now >= at => ended("reached"),
            _ => Settled::Holds,
        },
        Case::WindowOpened => match facts.target.as_deref().map(parse_window) {
            Some(Ok(window)) => match window.next(now) {
                Some((open, close)) if open <= now => ended_with(
                    "opened",
                    format!("open until {}", iso(Some(close)).unwrap_or_default()),
                ),
                Some(_) => Settled::Holds,
                None => ended_with("closed", "the window has already closed".to_owned()),
            },
            _ => Settled::Holds,
        },
        Case::LocalJobsDone => match facts
            .local_jobs
            .as_ref()
            .map(|jobs| local_jobs::verdict(jobs, facts.target.as_deref()))
        {
            Some(JobsVerdict::Settled) => ended("settled"),
            Some(JobsVerdict::Died) => ended_with(
                "died",
                format!(
                    "the omp child they ran in is gone or was relaunched: they died without a result. Last seen running:\n{}",
                    facts.detail.as_deref().unwrap_or("nothing named")
                ),
            ),
            Some(JobsVerdict::Holds) | None => Settled::Holds,
        },
        Case::Timeout => match facts.due {
            Some(due) if now >= due => ended("elapsed"),
            _ => Settled::Holds,
        },
        // Handled by their own event source or probe runner, never by this fact pass.
        Case::SlackReply | Case::Probe(_) => Settled::Holds,
    }
}

/// Whether reading `case` asks GitHub or an outside system: read at most once per [`NETWORK_TTL_SECONDS`] per card.
fn networked(case: &Case) -> bool {
    matches!(
        case,
        Case::TrunkChecksDone | Case::RunDone | Case::OutsidePrMerged | Case::OverlordLive
    )
}

/// What the engine reads from outside the store, and how a probe runs; a test fakes it.
pub trait EngineOps: Send + Sync + std::fmt::Debug {
    /// The checks on `sha` of `repo`.
    fn commit_checks<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        repo: &'a str,
        sha: &'a str,
    ) -> BoxFuture<'a, ChecksVerdict>;
    fn run_status<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        repo: &'a str,
        run_id: u64,
    ) -> BoxFuture<'a, RunStatus>;
    /// The pull request at `url`: its state and merge commit.
    fn pr_state<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, (PrState, Option<String>)>;
    /// The pull request at `url` when no `task_links` row holds its checks: its state and check verdict on its head.
    fn pr_checks<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, (PrState, Option<ChecksVerdict>)>;
    /// Whether the overlord commit `sha` runs where it ships; none when GitHub cannot say.
    fn sha_live<'a>(&'a self, s: &'a Swarm, sha: &'a str) -> BoxFuture<'a, Option<bool>>;
    /// The first overlord release that contains `sha`.
    fn first_release<'a>(&'a self, s: &'a Swarm, sha: &'a str) -> BoxFuture<'a, FirstRelease>;
    fn node_online(&self, node: &str) -> bool;
    /// What the agent of `pane` runs of its own now: its sub-agents and background jobs, as omp says.
    fn local_jobs<'a>(&'a self, s: &'a Swarm, pane: &'a str) -> BoxFuture<'a, LocalJobs>;
    /// One run of `condition` for `card`, on a read-scoped token minted for it.
    fn probe<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        card: &'a BlockerRow,
        condition: &'a Condition,
        timeout_s: u32,
    ) -> BoxFuture<'a, ProbeRun>;
}

/// Production's: `gh` through `exec`, the nodes' uplinks.
#[derive(Debug)]
pub struct RealOps {
    exec: Arc<dyn Exec>,
    links: Arc<Links>,
}

impl RealOps {
    pub fn new(exec: Arc<dyn Exec>, links: Arc<Links>) -> RealOps {
        RealOps { exec, links }
    }
}

impl EngineOps for RealOps {
    fn commit_checks<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        repo: &'a str,
        sha: &'a str,
    ) -> BoxFuture<'a, ChecksVerdict> {
        Box::pin(async move {
            let auth = repo_auth(&s.db, &self.exec, &s.github, key, repo).await?;
            readers::commit_checks(self.exec.as_ref(), auth.env(), repo, sha).await
        })
    }

    fn run_status<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        repo: &'a str,
        run_id: u64,
    ) -> BoxFuture<'a, RunStatus> {
        Box::pin(async move {
            let auth = repo_auth(&s.db, &self.exec, &s.github, key, repo).await?;
            readers::run_status(self.exec.as_ref(), auth.env(), repo, run_id).await
        })
    }

    fn pr_state<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, (PrState, Option<String>)> {
        Box::pin(async move {
            let pr = s.github.url_pr(&self.exec, url).await?;
            let (mut state, mut sha) = (pr.state, pr.merge_sha);
            // A pull request merged in a train is closed on GitHub with a comment: it is merged all the same.
            if state == PrState::Closed {
                let trains = crate::merge::train::merged_in_train_commits(&s.db(), key)?;
                if let Some(commit) = trains.get(&url.to_lowercase()) {
                    state = PrState::Merged;
                    sha = Some(commit.clone());
                }
            }
            Ok((state, sha))
        })
    }

    fn pr_checks<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, (PrState, Option<ChecksVerdict>)> {
        Box::pin(async move {
            let Some((repo, number)) = pr_ref(url) else {
                return Err(Error::refused(format!(
                    "not a GitHub pull request URL: {url}"
                )));
            };
            let ignored = crate::merge::gh::ignored_checks(&s.db(), key)?;
            let auth = repo_auth(&s.db, &self.exec, &s.github, key, &repo).await?;
            let exec = Arc::clone(&self.exec);
            let (mut state, rollup) = tokio::task::spawn_blocking(move || {
                use crate::merge::gh_rest;
                let now = crate::github_quota::wall_now();
                let pr =
                    gh_rest::pull(exec.as_ref(), &auth, &repo, number, now)?.ok_or_else(|| {
                        Error::internal(format!(
                            "{repo}#{number}: GitHub knows no such pull request"
                        ))
                    })?;
                let state = pr.pr_state();
                let rollup = if state == PrState::Open {
                    gh_rest::checks(exec.as_ref(), &auth, &repo, &pr.head.sha, now)?
                } else {
                    Vec::new()
                };
                Ok::<_, Error>((state, rollup))
            })
            .await
            .map_err(Error::internal)??;
            if state == PrState::Closed {
                let trains = crate::merge::train::merged_in_train_commits(&s.db(), key)?;
                if trains.contains_key(&url.to_lowercase()) {
                    state = PrState::Merged;
                }
            }
            let (checks, failed_name) = crate::merge::ci::rollup_verdict(&rollup, &ignored);
            let verdict = match checks {
                PrChecks::Pass => Some(ChecksVerdict::Passed),
                PrChecks::Pending => Some(ChecksVerdict::Pending),
                PrChecks::Fail => Some(ChecksVerdict::Failed(failed_name.unwrap_or_default())),
                PrChecks::None => None,
            };
            Ok((state, verdict))
        })
    }

    fn sha_live<'a>(&'a self, s: &'a Swarm, sha: &'a str) -> BoxFuture<'a, Option<bool>> {
        Box::pin(async move {
            let ship = Ship::of(&s.env, &s.github).await;
            let (exec, sha) = (Arc::clone(&self.exec), sha.to_owned());
            tokio::task::spawn_blocking(move || ship.sha_live(exec.as_ref(), &sha))
                .await
                .map_err(Error::internal)
        })
    }

    fn first_release<'a>(&'a self, s: &'a Swarm, sha: &'a str) -> BoxFuture<'a, FirstRelease> {
        Box::pin(async move {
            let app = s
                .github
                .app_auth(overlord_core::version::RELEASE_REPO)
                .await
                .unwrap_or_default();
            let (exec, sha) = (Arc::clone(&self.exec), sha.to_owned());
            tokio::task::spawn_blocking(move || {
                match crate::upgrade::release::first_release_containing(
                    exec.as_ref(),
                    app.as_ref(),
                    &sha,
                ) {
                    Some(Some(release)) => FirstRelease::Tag(release.tag),
                    Some(None) => FirstRelease::NoneYet,
                    None => FirstRelease::Unknown,
                }
            })
            .await
            .map_err(Error::internal)
        })
    }

    fn node_online(&self, node: &str) -> bool {
        // A name a revoked node held may enroll again: the sessions the old one parked for good never resume on it.
        let revoked = self.links.placed.all().into_iter().any(|p| {
            p.node_name == node && p.parked.is_some_and(|k| k.reason == ParkReason::Revoked)
        });
        !revoked && self.links.live().iter().any(|n| n.name == node && n.online)
    }

    fn local_jobs<'a>(&'a self, s: &'a Swarm, pane: &'a str) -> BoxFuture<'a, LocalJobs> {
        s.host.local_jobs(pane)
    }

    fn probe<'a>(
        &'a self,
        s: &'a Swarm,
        key: &'a str,
        card: &'a BlockerRow,
        condition: &'a Condition,
        timeout_s: u32,
    ) -> BoxFuture<'a, ProbeRun> {
        Box::pin(async move {
            let token = match issue_condition_token(&s.db(), key, s.now()) {
                Ok(token) => token,
                Err(e) => return Ok(ProbeRun::Broken(e.message().to_owned())),
            };
            let run = watch::run_with_token(
                &s.env,
                key,
                &token,
                condition,
                &watch::args_of(card.target.as_deref()),
                card.raised_ts,
                timeout_s,
            )
            .await;
            if let Err(e) = revoke_token(&s.db(), &token, s.now()) {
                tracing::info!(
                    "blockers: {key} B{}: revoke token: {}",
                    card.id,
                    e.message()
                );
            }
            Ok(run)
        })
    }
}

/// What the pass remembers between rounds: when each card last tried an outside read.
#[derive(Debug, Default)]
pub struct Memory {
    read: HashMap<i64, f64>,
}

impl Memory {
    /// Record the attempt before querying, so a failed read is throttled too.
    fn start_poll(&mut self, card_id: i64, now: f64) -> bool {
        if self
            .read
            .get(&card_id)
            .is_some_and(|at| now - at < NETWORK_TTL_SECONDS)
        {
            return false;
        }
        self.read.insert(card_id, now);
        true
    }
}

/// The boot loop's `blockers` pass.
#[derive(Debug)]
pub struct BlockersPass {
    ops: Arc<dyn EngineOps>,
    memory: Memory,
    wakes: wake::DispatchPool,
}

impl BlockersPass {
    pub fn new(exec: Arc<dyn Exec>, links: Arc<Links>) -> BlockersPass {
        BlockersPass::with_ops(Arc::new(RealOps::new(exec, links)))
    }

    pub fn with_ops(ops: Arc<dyn EngineOps>) -> BlockersPass {
        BlockersPass {
            ops,
            memory: Memory::default(),
            wakes: wake::DispatchPool::default(),
        }
    }
}

impl Pass for BlockersPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Err(e) = self.wakes.tick(s) {
                tracing::warn!(error = %e.message(), "wait wake dispatch tick failed");
            }
            settle_all(s, self.ops.as_ref(), &mut self.memory, s.now()).await;
            // Events from a pass's own writes do not retrigger it. Give new decisions spare slots now.
            if let Err(e) = self.wakes.schedule(s) {
                tracing::warn!(error = %e.message(), "wait wake dispatch scheduling failed");
            }
            Ok(())
        })
    }
}

/// Settle every workspace's cards and links. A workspace that fails is logged and the next one runs.
pub async fn settle_all(s: &Swarm, ops: &dyn EngineOps, memory: &mut Memory, now: f64) {
    let keys = match crate::store::workspaces::workspace_keys(&s.db()) {
        Ok(keys) => keys,
        Err(e) => {
            tracing::info!("blockers: {}", e.message());
            return;
        }
    };
    // Card ids are global. Keep all workspaces' attempts until they no longer affect throttling.
    memory.read.retain(|_, at| now - *at < NETWORK_TTL_SECONDS);
    for key in keys {
        if let Err(e) = settle_workspace(s, ops, memory, &key, now).await {
            tracing::info!("blockers: {key}: {}", e.message());
        }
    }
}

async fn settle_workspace(
    s: &Swarm,
    ops: &dyn EngineOps,
    memory: &mut Memory,
    key: &str,
    now: f64,
) -> Result<(), Error> {
    let all = tickets::list(&s.db(), key)?;
    let by_slug: HashMap<&str, &Ticket> = all.iter().map(|t| (t.slug.as_str(), t)).collect();
    let closed = |slug: &str| by_slug.get(slug).is_none_or(|t| t.closed.is_some());

    close_records_of_closed(s, key, &closed, now)?;
    close_cards_of_retired(s, key, &by_slug, now)?;
    blockers::sync_wait_wake_failures(&s.db(), key, now)?;
    settle_reviews(s, key, now).await?;
    let open = blockers::open_all(&s.db(), key)?;
    for card in open.iter().filter(|c| c.kind == BlockerKind::Wait) {
        if matches!(
            Case::parse(&card.name),
            Ok(Case::Probe(_) | Case::SlackReply)
        ) {
            continue;
        }
        if let Err(e) = settle_card(s, ops, memory, key, card, now).await {
            tracing::info!("blockers: {key} B{}: {}", card.id, e.message());
        }
    }
    // Reconcile obsolete cards first so a new attached head's CI wait replaces its old card this round.
    raise_derived(s, key, &all, now)?;
    run_probes(s, ops, key, &open, now).await?;
    clear_local_jobs_alerts(s, key, now)?;
    wake_migration_clears(s, key, now).await?;
    resolve_links(s, key, &by_slug, now).await
}

/// The `cleared_by` a one-time data migration stamps on a card it clears, so the engine tells the holder once (a
/// migration runs no notice of its own) and so autoclose counts the clear as a hand clear (`idleness::autoclose`),
/// keeping the ticket open until its holder takes a turn.
pub const MIGRATION_CLEAR: &str = "migration";

/// Tell the holder of every card a migration cleared ([`MIGRATION_CLEAR`]) that no pass has woken yet, then mark it
/// woken so it is told once: `[<slug>] B<id> <name> ended: removed`, the migration's outcome below it.
async fn wake_migration_clears(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    let cards = blockers::cleared_by_unwoken(&s.db(), key, MIGRATION_CLEAR)?;
    for card in cards {
        let detail = card.outcome.clone().unwrap_or_default();
        wake(s, key, &card, "removed", Some(&detail), now).await;
        // `wake` marks it woken when the notice got through; mark it anyway so an unreachable holder (a gone session)
        // is not retried on every pass.
        blockers::mark_woken(&s.db(), key, card.id, now)?;
    }
    Ok(())
}

/// A closed ticket's open cards end and its open links resolve, quietly: nobody is left to wake.
fn close_records_of_closed(
    s: &Swarm,
    key: &str,
    closed: &dyn Fn(&str) -> bool,
    now: f64,
) -> Result<(), Error> {
    let db = s.db();
    for card in blockers::open_all(&db, key)? {
        if closed(&card.slug) {
            blockers::clear(&db, key, card.id, "overlord", "ticket-closed", now)?;
        }
    }
    for dep in task_deps::open_all(&db, key)? {
        if closed(&dep.slug) {
            task_deps::resolve(&db, key, &dep.slug, &dep.on_slug, "ticket-closed", now)?;
        }
    }
    Ok(())
}

/// A card ends when the session it stands for is retired or gone: any card of a ticket that session holds, and a rule
/// card it raised (a refusal records the session's own call, wherever its ticket went since).
fn close_cards_of_retired(
    s: &Swarm,
    key: &str,
    by_slug: &HashMap<&str, &Ticket>,
    now: f64,
) -> Result<(), Error> {
    let db = s.db();
    let mut gone: HashMap<String, bool> = HashMap::new();
    let mut is_gone = |name: &str| -> Result<bool, Error> {
        if let Some(&g) = gone.get(name) {
            return Ok(g);
        }
        let g = no_record(&db, key, name)?.is_some();
        gone.insert(name.to_owned(), g);
        Ok(g)
    };
    let mut ended = Vec::new();
    for card in blockers::open_all(&db, key)? {
        // A retired session can return to the same assignment. Only acknowledgment or assignment end clears its
        // delivery failure, not the current process's retirement.
        if card.name == blockers::WAIT_WAKE_FAILED {
            continue;
        }
        let holder = by_slug
            .get(card.slug.as_str())
            .and_then(|t| t.session.as_deref());
        let holder_gone = match holder {
            Some(name) => is_gone(name)?,
            None => false,
        };
        let raiser_gone = card.kind == BlockerKind::Rule && is_gone(&card.raised_by)?;
        if holder_gone || raiser_gone {
            ended.push(card.id);
        }
    }
    for id in ended {
        blockers::clear(&db, key, id, "overlord", "session-retired", now)?;
    }
    Ok(())
}

/// The case Overlord opens for a derived wait, and the sentence its card shows (D3).
fn derived_case(kind: WaitingKind) -> Option<Case> {
    match kind {
        WaitingKind::CiRunning => Some(Case::PrChecksDone),
        WaitingKind::MergePreparing | WaitingKind::MergeCalled | WaitingKind::BaseBusy => {
            Some(Case::PrMerged)
        }
        // `MergeNeedsReview` among them: its holder must act, not Overlord.
        _ => None,
    }
}

/// Open the card of every ticket whose `waiting_on` derives a wait that has none.
fn raise_derived(s: &Swarm, key: &str, all: &[Ticket], now: f64) -> Result<(), Error> {
    let db = s.db();
    for (slug, wait) in waiting_on(&db, key, all, now)? {
        let Some(case) = derived_case(wait.kind) else {
            continue;
        };
        // One derived card of a case per ticket: an open one (targeted or raised before targets) stands until it ends.
        let name = case.name();
        if blockers::open_of(&db, key, &slug)?
            .iter()
            .any(|c| c.kind == BlockerKind::Wait && c.name == name)
        {
            continue;
        }
        // A merge card is about the one pull request its ticket's newest slot holds.
        let (target, detail) = if case == Case::PrMerged {
            let target = crate::merge::slots::live_slots(&db, key)?
                .into_iter()
                .filter(|m| m.slug == slug && m.pr.is_some())
                .max_by(|a, b| a.ordered_ts.total_cmp(&b.ordered_ts))
                .and_then(|m| {
                    m.pr.map(|n| format!("https://github.com/{}/pull/{n}", m.repo))
                });
            (target, None)
        } else if let Some(ci) = wait.attached_ci {
            (Some(ci.url), Some(format!("{}:{}", ci.slot_no, ci.head)))
        } else {
            (None, None)
        };
        let prose = if wait.detail.is_empty() {
            &wait.text
        } else {
            &wait.detail
        };
        blockers::raise(
            &db,
            key,
            &NewBlocker {
                slug: &slug,
                kind: BlockerKind::Wait,
                name: &name,
                target: target.as_deref(),
                prose,
                detail: detail.as_deref(),
                owner: None,
                raised_by: "overlord",
                next_ts: None,
                every_s: None,
            },
            now,
        )?;
    }
    Ok(())
}

/// `(o/r, n)` of `https://github.com/o/r/pull/<n>`, the repository lowercased as `task_links` stores it.
fn pr_ref(url: &str) -> Option<(String, i64)> {
    let rest = url.trim_end_matches('/').split_once("github.com/")?.1;
    let (repo, n) = rest.rsplit_once("/pull/")?;
    Some((repo.to_lowercase(), n.parse().ok()?))
}

/// `o/r` of `https://github.com/o/r/actions/runs/<id>`.
fn run_repo(url: &str) -> Option<&str> {
    let rest = url.split_once("github.com/")?.1;
    Some(rest.split_once("/actions/")?.0)
}

/// Read what `case` needs for `card`. The store's facts are read at once; the outside ones through `ops`.
/// `None` when a PR-check wait has no matching PR or its fallback poll isn't due yet. The flag with the facts
/// marks a fallback poll, whose next read is throttled even though linked PR checks can be read on every pass.
async fn read_facts(
    s: &Swarm,
    ops: &dyn EngineOps,
    memory: &mut Memory,
    key: &str,
    card: &BlockerRow,
    case: &Case,
    now: f64,
) -> Result<Option<(CaseFacts, bool)>, Error> {
    let mut facts = CaseFacts {
        slug: card.slug.clone(),
        target: card.target.clone(),
        due: card.next_ts,
        ..CaseFacts::default()
    };
    let mut polled_network = false;
    let target = card.target.as_deref();
    match case {
        Case::PrChecksDone => {
            let (stored_link, stored_verdict, fallback_url) = {
                let db = s.db();
                let (link, url) = if let Some((slot, _)) = attached_ci_scope(card) {
                    let link = links_of(&db, key, &card.slug)?
                        .into_iter()
                        .find(|l| l.slot_no == Some(slot) && l.pr.is_some());
                    let url = link.as_ref().and_then(|l| {
                        l.pr.map(|pr| format!("https://github.com/{}/pull/{pr}", l.repo))
                    });
                    (link, url)
                } else {
                    let pr = match target.and_then(pr_ref) {
                        Some(pr) => Some(pr),
                        None => primary_pr(&db, key, &card.slug)?,
                    };
                    let link = match &pr {
                        Some((repo, n)) => links_of(&db, key, &card.slug)?
                            .into_iter()
                            .find(|l| l.pr == Some(*n) && l.repo.eq_ignore_ascii_case(repo)),
                        None => None,
                    };
                    let url = target.map(str::to_owned).or_else(|| {
                        pr.map(|(repo, n)| format!("https://github.com/{repo}/pull/{n}"))
                    });
                    (link, url)
                };
                if let Some(link) = link {
                    let link_id = link.link_id;
                    let link_verdict = crate::merge::ci::link_verdict(&db, key, link_id)?;
                    let checks = match link_verdict {
                        Some(PrChecks::Pass) => Some(ChecksVerdict::Passed),
                        Some(PrChecks::Pending) => Some(ChecksVerdict::Pending),
                        Some(PrChecks::Fail) => {
                            let name = checks_of(&db, key, link_id)?
                                .and_then(|(_, checks)| {
                                    checks.into_iter().find(|c| {
                                        c.state == overlord_core::github::CheckState::Fail
                                    })
                                })
                                .map_or_else(String::new, |c| c.check.name);
                            Some(ChecksVerdict::Failed(name))
                        }
                        Some(PrChecks::None) | None => None,
                    };
                    // Only fall back to polling GitHub when no checks have been recorded on the link yet
                    // (`link_verdict.is_none()`), not when checks were synced and every one was filtered out
                    // (`Some(PrChecks::None)`).
                    let needs_fallback = link.state == LinkState::Open && link_verdict.is_none();
                    (
                        Some(link.state),
                        checks,
                        needs_fallback.then_some(url).flatten(),
                    )
                } else {
                    (None, None, url)
                }
            };
            if let Some(url) = fallback_url {
                // Either no `task_links` row holds this PR (e.g. a bot-opened release PR) or the link has no checks
                // recorded yet: poll GitHub directly, throttled by `NETWORK_TTL_SECONDS`.
                if !memory.start_poll(card.id, now) {
                    return Ok(None);
                }
                let (state, checks) = ops.pr_checks(s, key, &url).await?;
                facts.link = Some(LinkState::from(state));
                facts.checks = checks;
                polled_network = true;
            } else if stored_link.is_some() {
                facts.link = stored_link;
                facts.checks = stored_verdict;
            } else {
                return Ok(None);
            }
        }
        Case::TrunkChecksDone => {
            let merged = {
                let db = s.db();
                let Some((repo, n)) = target.and_then(pr_ref) else {
                    return Ok(None);
                };
                links_of(&db, key, &card.slug)?
                    .into_iter()
                    .find(|l| l.pr == Some(n) && l.repo.eq_ignore_ascii_case(&repo))
                    .and_then(|l| l.merge_sha.map(|sha| (l.repo, sha)))
            };
            if let Some((repo, sha)) = merged {
                facts.checks = Some(ops.commit_checks(s, key, &repo, &sha).await?);
            } else if let Some(url) = target
                && let Some((repo, _)) = pr_ref(url)
                && let (PrState::Merged, Some(sha)) = ops.pr_state(s, key, url).await?
            {
                facts.checks = Some(ops.commit_checks(s, key, &repo, &sha).await?);
            }
        }
        Case::RunDone => {
            if let (Some(url), Some(run)) = (target, target.and_then(RunRef::parse))
                && let Some(repo) = run_repo(url)
            {
                facts.run = Some(ops.run_status(s, key, repo, run.run_id).await?);
            }
        }
        Case::PrMerged => {
            let db = s.db();
            let mut links = links_of(&db, key, &card.slug)?;
            // Overlord's own card names the pull request it was raised about: only that one settles it, never the
            // ticket's other pull requests (the re-raise loop on a ticket with several).
            let scoped = target.and_then(pr_ref);
            if let Some((repo, n)) = &scoped {
                links.retain(|l| l.pr == Some(*n) && l.repo.eq_ignore_ascii_case(repo));
            }
            let all_merged = links.iter().any(|l| l.state == LinkState::Merged)
                && !links.iter().any(|l| l.state.is_left());
            let all_closed =
                !links.is_empty() && links.iter().all(|l| l.state == LinkState::Closed);
            facts.merge = Some(if all_merged {
                MergeFact::Merged
            } else if all_closed {
                MergeFact::Closed
            } else {
                // Read off the slot itself: `waiting_on` would name this very card first, never the expiry nor the
                // missing review.
                let slot = crate::merge::slots::live_slots(&db, key)?
                    .into_iter()
                    .filter(|slot| slot.slug == card.slug)
                    .filter(|slot| {
                        scoped.as_ref().is_none_or(|(repo, n)| {
                            slot.pr == Some(*n) && slot.repo.eq_ignore_ascii_case(repo)
                        })
                    })
                    .max_by_key(|slot| slot.slot_no);
                match slot {
                    Some(slot) if slot.state == crate::merge::slots::SlotState::Expired => {
                        MergeFact::Expired
                    }
                    Some(slot) => match crate::merge::slots::review_missing(&db, key, &slot)? {
                        Some(reason) => {
                            if crate::merge::ci::slot_ci(&db, key, slot.slot_no)?
                                .is_some_and(|ci| slot_checks_running(&slot, &ci))
                            {
                                facts.checks = Some(ChecksVerdict::Pending);
                            }
                            MergeFact::ReviewMissing(reason)
                        }
                        None => MergeFact::Pending,
                    },
                    None => MergeFact::Pending,
                }
            });
        }
        Case::OutsidePrMerged => {
            if let Some(url) = target {
                facts.pr = Some(ops.pr_state(s, key, url).await?);
            }
        }
        Case::NodeOnline => {
            facts.node_online = target.map(|n| ops.node_online(n));
        }
        Case::OverlordLive => {
            if let Some(sha) = target {
                facts.live = ops.sha_live(s, sha).await?;
            }
        }
        Case::LocalJobsDone => {
            facts.detail.clone_from(&card.detail);
            let holder = record_of(&s.db(), key, &card.slug)?.session;
            let pane = match holder {
                Some(name) => find_session(&s.db(), &name, Some(key))?.map(|a| a.pane),
                None => None,
            };
            facts.local_jobs = match pane {
                // No session holds it, or its record is gone: the retired pass ends the card.
                None => None,
                Some(None) => Some(LocalJobs::Gone),
                Some(Some(pane)) if pane.is_empty() => Some(LocalJobs::Gone),
                Some(Some(pane)) => Some(ops.local_jobs(s, &pane).await?),
            };
        }
        Case::DatetimeReached
        | Case::WindowOpened
        | Case::Timeout
        | Case::SlackReply
        | Case::Probe(_) => {}
    }
    Ok(Some((facts, polled_network)))
}

/// A `local-jobs-done` card that holds: its sentence and detail follow what runs now, and past
/// `idleness.local-jobs-bound-minutes` a broken-agent [`local_jobs::CAUSE_OVERRAN`] card names what still runs, its
/// holder told once.
async fn keep_local_jobs(
    s: &Swarm,
    key: &str,
    card: &BlockerRow,
    jobs: &LocalJobs,
    now: f64,
) -> Result<(), Error> {
    let LocalJobs::Live {
        subagents,
        background,
        ..
    } = jobs
    else {
        return Ok(());
    };
    let prose = local_jobs::prose(subagents, *background);
    let detail = local_jobs::detail(subagents, *background, card.raised_ts);
    let bound = stored_minutes(
        &s.db(),
        key,
        LOCAL_JOBS_BOUND_SETTING,
        LOCAL_JOBS_BOUND_MINUTES,
    )?;
    let fresh = {
        let db = s.db();
        blockers::set_text(&db, key, card.id, &prose, Some(&detail))?;
        if !local_jobs::overran(card.raised_ts, now, bound) {
            return Ok(());
        }
        let minutes = (bound / 60.0).round();
        let alert = format!(
            "B{} waited {minutes} min on its {} and they still run",
            card.id,
            local_jobs::summary(subagents, *background)
        );
        blockers::raise(
            &db,
            key,
            &NewBlocker {
                slug: &card.slug,
                kind: BlockerKind::BrokenAgent,
                name: local_jobs::CAUSE_OVERRAN,
                target: None,
                prose: &alert,
                detail: Some(&detail),
                owner: None,
                raised_by: "overlord",
                next_ts: None,
                every_s: None,
            },
            now,
        )?
        .1
    };
    if fresh {
        let subject = format!(
            "B{} wait-local-jobs-done past its bound: check them (agent://, proc://), cancel or finish what hangs",
            card.id
        );
        tell_holder(s, key, &card.slug, &subject, Some(&detail)).await;
    }
    Ok(())
}

/// The alerts a `local-jobs-done` wait leaves: an overrun one ends once no such wait holds its ticket; a died one once
/// the ticket's stop is recorded again (its session declared, asked or linked).
fn clear_local_jobs_alerts(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    let db = s.db();
    let wait = Case::LocalJobsDone.name();
    for card in blockers::open_all(&db, key)? {
        if card.kind != BlockerKind::BrokenAgent {
            continue;
        }
        let open = blockers::open_of(&db, key, &card.slug)?;
        let ends = if card.name == local_jobs::CAUSE_OVERRAN {
            !open
                .iter()
                .any(|c| c.kind == BlockerKind::Wait && c.name == wait)
        } else if card.name == local_jobs::CAUSE_DIED {
            let holder = record_of(&db, key, &card.slug)?.session;
            covered(&db, key, &card.slug, holder.as_deref(), now)?.declared()
        } else {
            false
        };
        if ends {
            blockers::clear(&db, key, card.id, "overlord", "cleared", now)?;
        }
    }
    Ok(())
}

async fn settle_card(
    s: &Swarm,
    ops: &dyn EngineOps,
    memory: &mut Memory,
    key: &str,
    card: &BlockerRow,
    now: f64,
) -> Result<(), Error> {
    let case = Case::parse(&card.name)?;
    // A moment or a window is read off the card: it looks again at `next_ts`.
    if matches!(
        case,
        Case::DatetimeReached | Case::WindowOpened | Case::Timeout
    ) && card.next_ts.is_some_and(|at| at > now)
    {
        return Ok(());
    }
    let known = match (&case, card.target.as_deref()) {
        (Case::OutsidePrMerged, Some(url)) => settled_in_store(&s.db(), key, url)?,
        _ => None,
    };
    if known.is_none() && networked(&case) && !memory.start_poll(card.id, now) {
        return Ok(());
    }
    let Some(evaluated) = blockers::wait_generation(&s.db(), key, &card.slug)? else {
        return Ok(());
    };
    if attached_ci_wait_superseded(&s.db(), key, card)? {
        settle_with_notice(
            s,
            key,
            card,
            &evaluated,
            "head-moved",
            Some("The attached head changed. Check the new head's CI and owner review."),
            now,
        )
        .await?;
        return Ok(());
    }
    let (facts, polled_network) = if let Some(pr) = known {
        (
            CaseFacts {
                slug: card.slug.clone(),
                target: card.target.clone(),
                pr: Some(pr),
                ..CaseFacts::default()
            },
            false,
        )
    } else {
        let Some(read) = read_facts(s, ops, memory, key, card, &case, now).await? else {
            return Ok(());
        };
        read
    };
    match decide(&case, &facts, now) {
        Settled::Ended(outcome, detail) => {
            let cleared =
                settle_with_notice(s, key, card, &evaluated, &outcome, detail.as_deref(), now)
                    .await?;
            if cleared && case == Case::LocalJobsDone && outcome == "died" {
                open_broken(
                    &s.db(),
                    key,
                    &card.slug,
                    BlockerKind::BrokenAgent,
                    local_jobs::CAUSE_DIED,
                    &format!(
                        "B{}: the sub-agents and background jobs it waited on died with their omp child",
                        card.id
                    ),
                    card.detail.as_deref(),
                    now,
                )?;
            }
        }
        Settled::Holds => {
            let next_ts = if case.is_scheduled_future() {
                card.next_ts
            } else if networked(&case) || polled_network {
                Some(now + NETWORK_TTL_SECONDS)
            } else {
                None
            };
            blockers::record_check(&s.db(), key, card.id, card.checks + 1, next_ts, now)?;
            if let Some(jobs) = &facts.local_jobs {
                keep_local_jobs(s, key, card, jobs, now).await?;
            }
            if case == Case::OverlordLive && facts.live == Some(false) {
                name_the_upgrade(s, ops, key, card).await?;
            }
        }
    }
    Ok(())
}

/// What an `overlord-live` card that holds waits on, as its sentence: the user's upgrade to a release containing the
/// commit, and the first one that does (`v1.4.0`), or that none does yet.
pub(crate) fn upgrade_prose(user: &str, sha: &str, first: &FirstRelease) -> String {
    let sha7 = crate::sha::short(sha);
    let release = match first {
        FirstRelease::Tag(tag) => format!("first release: {tag}"),
        FirstRelease::NoneYet => "no release contains it yet".to_owned(),
        FirstRelease::Unknown => "first release unknown: GitHub did not say".to_owned(),
    };
    format!("Needs {user} to upgrade to a version containing {sha7} ({release})")
}

/// Name in the sentence of the `overlord-live` card `card`, not live yet, who it waits on and for what
/// ([`upgrade_prose`]); once it names a release GitHub is not asked again.
async fn name_the_upgrade(
    s: &Swarm,
    ops: &dyn EngineOps,
    key: &str,
    card: &BlockerRow,
) -> Result<(), Error> {
    let Some(sha) = card.target.as_deref() else {
        return Ok(());
    };
    if card.prose.contains("(first release: ") {
        return Ok(());
    }
    let first = ops.first_release(s, sha).await?;
    let user = crate::vocab::user_name(&s.db(), key)?.unwrap_or_else(|| "the user".to_owned());
    let prose = upgrade_prose(&user, sha, &first);
    blockers::set_text(&s.db(), key, card.id, &prose, card.detail.as_deref())
}

/// Tell the session that holds `slug` `subject` (a notice from Overlord, the detail fenced as data); whether it went.
async fn tell_holder(
    s: &Swarm,
    key: &str,
    slug: &str,
    subject: &str,
    detail: Option<&str>,
) -> bool {
    let record = match record_of(&s.db(), key, slug) {
        Ok(record) => record,
        Err(e) => {
            tracing::info!("blockers: {key} {slug}: {}", e.message());
            return false;
        }
    };
    let Some(session) = record.session else {
        return false;
    };
    let body = detail.map_or_else(String::new, |d| {
        format!("{UNTRUSTED_NOTE}\n{}", untrusted("blocker", d))
    });
    let notice = Notice {
        tag: slug,
        subject,
        from: OVERLORD,
        body: &body,
    };
    match tell(s.notify.as_ref(), &session, &notice).await {
        Ok(()) => true,
        Err(e) => {
            tracing::info!("blockers: {key} {slug}: tell {session}: {}", e.message());
            false
        }
    }
}

/// Tell the holder `card` ended (`[<slug>] B<id> <case slug> ended: <outcome>`, the detail below it), then record that.
pub async fn wake(
    s: &Swarm,
    key: &str,
    card: &BlockerRow,
    outcome: &str,
    detail: Option<&str>,
    now: f64,
) {
    let case = Case::parse(&card.name).map_or_else(|_| card.name.clone(), |c| c.slug());
    let subject = format!("B{} {case} ended: {outcome}", card.id);
    if tell_holder(s, key, &card.slug, &subject, detail).await {
        let marked = blockers::mark_woken(&s.db(), key, card.id, now);
        if let Err(e) = marked {
            tracing::info!("blockers: {key} B{}: {}", card.id, e.message());
        }
    }
}

async fn settle_with_notice(
    s: &Swarm,
    key: &str,
    card: &BlockerRow,
    evaluated: &WaitGeneration,
    outcome: &str,
    detail: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    let case = Case::parse(&card.name)?.slug();
    let subject = format!("B{} {case} ended: {outcome}", card.id);
    let detail = detail.map(|d| untrusted("blocker", d));
    let body = match (card.tracked_probe_wake, detail) {
        (true, Some(d)) => format!(
            "When the ticket is done, close it with `subject_close`; it won't close automatically.\n\n{UNTRUSTED_NOTE}\n{d}"
        ),
        (_, Some(d)) => format!("{UNTRUSTED_NOTE}\n{d}"),
        (_, None) => String::new(),
    };
    let notice = Notice {
        tag: &card.slug,
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    let settled = settle_wait(
        &s.db(),
        key,
        card,
        evaluated,
        outcome,
        &notice,
        s.clock.as_ref(),
        now,
    )?;
    match settled {
        WaitSettlement::Stale => Ok(false),
        WaitSettlement::Cleared => Ok(true),
        WaitSettlement::Inline(claim) => {
            wake::deliver(&s.db, s.clock.as_ref(), s.notify.as_ref(), claim).await?;
            Ok(true)
        }
    }
}

/// A card watching a custom condition waits for the main session's verdict while its `next_ts` is null: an accepted
/// condition makes it due now, a rejected one ends it with the main session's reasons, and every pending condition the
/// main session was not asked about yet is told to it once (`conditions::review`).
async fn settle_reviews(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    ask_condition_reviews(s, key, now).await?;
    let mut ended = Vec::new();
    {
        let db = s.db();
        for card in blockers::open_all(&db, key)? {
            let Ok(Case::Probe(name)) = Case::parse(&card.name) else {
                continue;
            };
            if card.next_ts.is_some()
                || !matches!(card.kind, BlockerKind::Wait | BlockerKind::Parked)
            {
                continue;
            }
            let Some(condition) = watch::lookup(&db, key, &name)? else {
                continue;
            };
            match condition.review {
                Review::Accepted | Review::Catalog => {
                    blockers::set_next(&db, key, card.id, Some(now))?;
                }
                Review::Rejected => {
                    let why = condition
                        .reasons
                        .unwrap_or_else(|| "no reasons recorded".to_owned());
                    if let Some(evaluated) = blockers::wait_generation(&db, key, &card.slug)? {
                        ended.push((card, why, evaluated));
                    }
                }
                Review::Pending => {}
            }
        }
    }
    for (card, why, evaluated) in ended {
        let detail = format!(
            "the main session rejected condition {}: {why}. Fix the script and propose it under another name, or use a catalog condition",
            card.name.trim_start_matches("probe:")
        );
        settle_with_notice(s, key, &card, &evaluated, "rejected", Some(&detail), now).await?;
    }
    Ok(())
}

/// Tell the main session each pending proposal it was not asked about yet; one the notice could not reach is asked
/// again on the next pass.
async fn ask_condition_reviews(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    let (main, unasked) = {
        let db = s.db();
        (main_name(&db, key)?, blockers::unasked_probes(&db, key)?)
    };
    for probe in unasked {
        let subject = crate::conditions::review::condition_notice_subject(&probe);
        let body = crate::conditions::review::condition_notice_body(&probe);
        let notice = Notice {
            tag: &probe.name,
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        match tell(s.notify.as_ref(), &main, &notice).await {
            Ok(()) => blockers::mark_probe_asked(&s.db(), key, &probe.name, now)?,
            Err(e) => tracing::info!(
                "conditions: {key} {}: tell {main}: {}",
                probe.name,
                e.message()
            ),
        }
    }
    Ok(())
}

/// Run the condition of every open card that watches one and is due, together; apply each answer. A wait card and a
/// parked card watching a condition end the same way: held, missing, or failed.
async fn run_probes(
    s: &Swarm,
    ops: &dyn EngineOps,
    key: &str,
    open: &[BlockerRow],
    now: f64,
) -> Result<(), Error> {
    let (timeout_s, broken_at) = {
        let db = s.db();
        (
            stored_int(&db, key, PROBE_TIMEOUT_SETTING, PROBE_TIMEOUT_SECONDS)?,
            stored_int(&db, key, PROBE_BROKEN_RUNS_SETTING, PROBE_BROKEN_RUNS)?,
        )
    };
    let timeout_s = u32::try_from(timeout_s.clamp(1, 600)).unwrap_or(60);
    let mut due = Vec::new();
    {
        let db = s.db();
        for card in open
            .iter()
            .filter(|c| matches!(c.kind, BlockerKind::Wait | BlockerKind::Parked))
        {
            let Ok(Case::Probe(name)) = Case::parse(&card.name) else {
                continue;
            };
            if card.next_ts.is_none_or(|at| at > now) {
                continue;
            }
            match watch::lookup(&db, key, &name)? {
                Some(condition) if condition.runnable() => {
                    if let Some(evaluated) = blockers::wait_generation(&db, key, &card.slug)? {
                        due.push((card, condition, evaluated));
                    }
                }
                Some(_) => {}
                None => tracing::info!(
                    "blockers: {key} B{}: condition {name} is not stored",
                    card.id
                ),
            }
        }
    }
    let runs = futures_util::future::join_all(due.iter().map(|(card, condition, _)| async move {
        match ops.probe(s, key, card, condition, timeout_s).await {
            Ok(run) => run,
            Err(e) => ProbeRun::Broken(e.message().to_owned()),
        }
    }))
    .await;
    for ((card, condition, evaluated), run) in due.iter().zip(runs) {
        let next = now + card.every_s.unwrap_or(300.0).max(60.0);
        let checks = card.checks + 1;
        let (outcome, out) = match run {
            ProbeRun::Held(out) => ("held", out),
            ProbeRun::Missing(out) => ("missing", out),
            ProbeRun::Failed(out) => ("failed", out),
            ProbeRun::NotYet(out) => {
                blockers::record_probe_run(
                    &s.db(),
                    key,
                    card.id,
                    next,
                    checks,
                    0,
                    Some(&out),
                    now,
                )?;
                continue;
            }
            ProbeRun::Broken(why) => {
                let broken = card.broken_runs + 1;
                blockers::record_probe_run(
                    &s.db(),
                    key,
                    card.id,
                    next,
                    checks,
                    broken,
                    Some(&why),
                    now,
                )?;
                if broken == broken_at {
                    let subject = format!("B{} wait-{} is broken", card.id, condition.name);
                    let detail = format!(
                        "condition {} is broken: {why}; fix it with `subject_block --case probe` or clear it",
                        condition.name
                    );
                    tell_holder(s, key, &card.slug, &subject, Some(&detail)).await;
                }
                continue;
            }
        };
        let detail = match outcome {
            "held" => out,
            "missing" => format!(
                "{} names something that does not exist: {out}",
                condition.name
            ),
            _ => format!("{} can no longer hold: {out}", condition.name),
        };
        settle_with_notice(s, key, card, evaluated, outcome, Some(&detail), now).await?;
    }
    Ok(())
}

/// Resolve the open link of every target ticket that closed: done when every pull request it had merged (or it had
/// none), else unmerged, which opens a broken-agent card on the waiter.
async fn resolve_links(
    s: &Swarm,
    key: &str,
    by_slug: &HashMap<&str, &Ticket>,
    now: f64,
) -> Result<(), Error> {
    let deps = task_deps::open_all(&s.db(), key)?;
    for dep in deps {
        if by_slug
            .get(dep.on_slug.as_str())
            .is_none_or(|t| t.closed.is_none())
        {
            continue;
        }
        let merged = links_of(&s.db(), key, &dep.on_slug)?
            .iter()
            .all(|l| l.state == LinkState::Merged);
        let on = &dep.on_slug;
        let (by, subject, detail) = if merged {
            (
                format!("done:{on}"),
                format!("Waits on {on} ended: done"),
                format!("{on} is done: {}", dep.reason),
            )
        } else {
            (
                format!("unmerged:{on}"),
                format!("Waits on {on} ended: closed without merging"),
                format!(
                    "{on} closed without merging; this task waited on it: {}",
                    dep.reason
                ),
            )
        };
        let resolved = {
            let db = s.db();
            let resolved = task_deps::resolve(&db, key, &dep.slug, on, &by, now)?;
            if resolved && !merged {
                open_broken(
                    &db,
                    key,
                    &dep.slug,
                    BlockerKind::BrokenAgent,
                    "dep-unmerged",
                    &format!("{on} closed without merging; this task waited on it"),
                    None,
                    now,
                )?;
            }
            resolved
        };
        if !resolved {
            continue;
        }
        if tell_holder(s, key, &dep.slug, &subject, Some(&detail)).await {
            task_deps::mark_woken(&s.db(), key, &dep.slug, on, now)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
pub(crate) mod fixture {
    //! A swarm over a throwaway state: main session `Lead`, worker `Ann` with tickets `a` (in a real worktree
    //! directory) and `b` (held by `Bob`), every notice recorded.

    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard};

    use overlord_core::FakeClock;
    use overlord_core::state::StateDir;
    use overlord_db::{Db, testdb};
    use overlord_testkit::World;
    use rusqlite::params;

    use crate::cron::index::SetEnabled;
    use crate::notice::RecordingNotify;
    use crate::rpc::backend::BoxFuture;
    use crate::session_files::session::SessionModel;
    use crate::session_host::{ForegroundProcess, Home, Launch, SessionHost, SessionPane};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::Swarm;
    use crate::swarm::hooks::NoHooks;
    use crate::swarm::models::CatalogModels;
    use crate::swarm::tickets::TicketHooks;

    pub const KEY: &str = "/test/engine";
    pub const T0: f64 = 1_800_000_000.0;

    /// A session host nothing asks anything of.
    #[derive(Debug, Default)]
    struct NoHost;

    fn unused<'a, T: Send + 'a>() -> BoxFuture<'a, T> {
        Box::pin(async { panic!("the engine asks the session host nothing") })
    }

    impl SessionHost for NoHost {
        fn open_home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Home> {
            unused()
        }
        fn start<'a>(&'a self, _: &'a str, _: &'a Launch) -> BoxFuture<'a, ()> {
            unused()
        }
        fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
            unused()
        }
        fn stop_for_relaunch<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
            unused()
        }
        fn prompt<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
            unused()
        }
        fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
            unused()
        }
        fn session_path(&self, _: Option<&SessionPane>) -> Option<String> {
            None
        }
        fn foreground<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
            unused()
        }
        fn is_main<'a>(&'a self, _: &'a SessionPane) -> BoxFuture<'a, bool> {
            unused()
        }
        fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
            unused()
        }
        fn switch_model<'a>(
            &'a self,
            _: &'a str,
            _: &'a SessionModel,
        ) -> BoxFuture<'a, SessionModel> {
            unused()
        }
        fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
            unused()
        }
    }

    pub struct Fixture {
        world: World,
        pub told: Arc<RecordingNotify>,
        pub clock: FakeClock,
        pub swarm: Swarm,
    }

    impl Fixture {
        pub fn new() -> Fixture {
            Self::with_db(|_| testdb())
        }

        pub fn persistent() -> Fixture {
            Self::with_db(Self::open_db)
        }

        fn open_db(world: &World) -> Db {
            Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap()
        }

        pub fn reopen_db(&self) {
            drop(std::mem::replace(&mut *self.db(), testdb()));
            *self.db() = Self::open_db(&self.world);
        }

        fn with_db(open: impl FnOnce(&World) -> Db) -> Fixture {
            let world = World::new();
            let state = StateDir::resolve(&world.env).unwrap();
            std::fs::create_dir_all(state.path()).unwrap();
            let worktree = state.path().join("wt-a");
            std::fs::create_dir_all(&worktree).unwrap();
            let worktree = worktree.to_string_lossy().into_owned();
            let db = open(&world);
            init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
            for name in ["Ann", "Bob"] {
                db.conn()
                    .execute(
                        "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
                        params![KEY, name, T0],
                    )
                    .unwrap();
            }
            for (slug, session, wt) in [("a", "Ann", Some(worktree.as_str())), ("b", "Bob", None)] {
                db.conn()
                    .execute(
                        "INSERT INTO subjects (workspace, slug, session, created_ts, worktree) VALUES (?, ?, ?, ?, ?)",
                        params![KEY, slug, session, T0, wt],
                    )
                    .unwrap();
            }
            let told = Arc::new(RecordingNotify::default());
            let clock = FakeClock::new(T0);
            let swarm = Swarm {
                db: Arc::new(Mutex::new(db)),
                host: Arc::new(NoHost),
                models: Arc::new(CatalogModels {
                    env: world.env.clone(),
                }),
                clock: Arc::new(clock.clone()),
                env: world.env.clone(),
                notify: Arc::<RecordingNotify>::clone(&told),
                random: Arc::new(|| 0.0),
                tickets: TicketHooks::baseline(),
                pause_cron: Arc::new(SetEnabled),
                hooks: Arc::new(NoHooks),
                github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
            };
            Fixture {
                world,
                told,
                clock,
                swarm,
            }
        }

        pub fn db(&self) -> MutexGuard<'_, Db> {
            self.swarm.db()
        }

        /// The notices sent so far: `(session, text)`.
        pub fn sent(&self) -> Vec<(String, String)> {
            self.told.sent.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::fixture::{Fixture, KEY, T0};
    use super::*;
    use crate::store::blockers::BlockerRow;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use rusqlite::params;

    fn facts(slug: &str, target: Option<&str>) -> CaseFacts {
        CaseFacts {
            slug: slug.to_owned(),
            target: target.map(str::to_owned),
            ..CaseFacts::default()
        }
    }

    fn case(name: &str) -> Case {
        Case::parse(name).unwrap()
    }

    fn end(outcome: &str, detail: Option<&str>) -> Settled {
        Settled::Ended(outcome.to_owned(), detail.map(str::to_owned))
    }

    #[test]
    fn pr_checks_end_passed_or_failed_naming_the_check_and_hold_while_pending() {
        let c = case("pr-checks-done");
        let with = |checks| CaseFacts {
            checks,
            link: Some(LinkState::Open),
            ..facts("a", None)
        };
        assert_eq!(
            decide(&c, &with(Some(ChecksVerdict::Pending)), T0),
            Settled::Holds
        );
        assert_eq!(decide(&c, &with(None), T0), Settled::Holds);
        assert_eq!(
            decide(&c, &with(Some(ChecksVerdict::Passed)), T0),
            end("passed", None)
        );
        assert_eq!(
            decide(&c, &with(Some(ChecksVerdict::Failed("lint".into()))), T0),
            end("failed", Some("lint"))
        );
        // A pull request that left GitHub's open state ends its wait on checks.
        let merged = CaseFacts {
            link: Some(LinkState::Merged),
            checks: Some(ChecksVerdict::Pending),
            ..facts("a", None)
        };
        assert_eq!(decide(&c, &merged, T0), end("merged", None));
        let closed = CaseFacts {
            link: Some(LinkState::Closed),
            ..facts("a", None)
        };
        assert_eq!(decide(&c, &closed, T0), end("closed", None));
    }

    #[test]
    fn trunk_checks_and_runs_take_their_fake_verdicts() {
        let trunk = case("trunk-checks-done");
        let with = |v| CaseFacts {
            checks: Some(v),
            ..facts("a", None)
        };
        assert_eq!(
            decide(&trunk, &with(ChecksVerdict::Pending), T0),
            Settled::Holds
        );
        assert_eq!(
            decide(&trunk, &with(ChecksVerdict::Passed), T0),
            end("passed", None)
        );
        assert_eq!(
            decide(&trunk, &with(ChecksVerdict::Failed("rust".into())), T0),
            end("failed", Some("rust"))
        );
        let run = case("run-done");
        let with = |r| CaseFacts {
            run: Some(r),
            ..facts("a", None)
        };
        assert_eq!(decide(&run, &with(RunStatus::Running), T0), Settled::Holds);
        assert_eq!(
            decide(&run, &with(RunStatus::Passed), T0),
            end("passed", None)
        );
        assert_eq!(
            decide(
                &run,
                &with(RunStatus::Failed("deploy cancelled".into())),
                T0
            ),
            end("failed", Some("deploy cancelled"))
        );
        assert_eq!(decide(&run, &facts("a", None), T0), Settled::Holds);
    }

    #[test]
    fn a_merge_ends_merged_expired_or_on_a_missing_review_and_an_outside_pull_request_merged_or_closed()
     {
        let merge = case("pr-merged");
        let with = |m| CaseFacts {
            merge: Some(m),
            ..facts("a", None)
        };
        assert_eq!(
            decide(&merge, &with(MergeFact::Pending), T0),
            Settled::Holds
        );
        assert_eq!(
            decide(&merge, &with(MergeFact::Merged), T0),
            end("merged", None)
        );
        assert_eq!(
            decide(&merge, &with(MergeFact::Expired), T0),
            end("expired", None)
        );
        assert_eq!(
            decide(
                &merge,
                &with(MergeFact::ReviewMissing(
                    "no owner review on abc1234: record it with `merge_review`".to_owned()
                )),
                T0
            ),
            end(
                "cant-hold",
                Some(
                    "its slot needs review: no owner review on abc1234: record it with `merge_review`; \
                     it waits on its holder, not on overlord"
                )
            )
        );
        let outside = case("outside-pr-merged");
        let url = "https://github.com/o/r/pull/7";
        let pr = |state, sha: Option<&str>| CaseFacts {
            pr: Some((state, sha.map(str::to_owned))),
            ..facts("a", Some(url))
        };
        assert_eq!(
            decide(&outside, &pr(PrState::Open, None), T0),
            Settled::Holds
        );
        assert_eq!(
            decide(&outside, &pr(PrState::Merged, Some("67516a8f0000")), T0),
            end("merged", Some("o/r#7 merged (67516a8)"))
        );
        assert_eq!(
            decide(&outside, &pr(PrState::Closed, None), T0),
            end("closed", Some("o/r#7 closed without merge"))
        );
    }

    #[test]
    fn a_node_coming_back_and_a_live_commit_end_their_waits() {
        let node = case("node-online");
        let up = |o| CaseFacts {
            node_online: Some(o),
            ..facts("a", Some("laptop"))
        };
        assert_eq!(decide(&node, &up(false), T0), Settled::Holds);
        assert_eq!(decide(&node, &up(true), T0), end("online", None));
        let live = case("overlord-live");
        let is = |o| CaseFacts {
            live: o,
            ..facts("a", Some("abc1234"))
        };
        assert_eq!(decide(&live, &is(None), T0), Settled::Holds);
        assert_eq!(decide(&live, &is(Some(false)), T0), Settled::Holds);
        assert_eq!(decide(&live, &is(Some(true)), T0), end("live", None));
    }

    #[test]
    fn a_datetime_ends_once_it_passes() {
        let c = case("datetime-reached");
        let at = parse_datetime("2026-12-22T09:00+01:00").unwrap();
        let f = facts("a", Some("2026-12-22T09:00+01:00"));
        assert_eq!(decide(&c, &f, at - 1.0), Settled::Holds);
        assert_eq!(decide(&c, &f, at), end("reached", None));
    }

    #[test]
    fn a_one_time_window_in_progress_is_open_and_one_that_closed_ends_closed() {
        let c = case("window-opened");
        let f = facts("a", Some("2026-12-20T02:00+01:00/2026-12-20T04:00+01:00"));
        let before = parse_datetime("2026-12-20T01:00+01:00").unwrap();
        let inside = parse_datetime("2026-12-20T03:00+01:00").unwrap();
        let after = parse_datetime("2026-12-20T05:00+01:00").unwrap();
        assert_eq!(decide(&c, &f, before), Settled::Holds);
        assert!(matches!(decide(&c, &f, inside), Settled::Ended(o, _) if o == "opened"));
        assert!(matches!(decide(&c, &f, after), Settled::Ended(o, _) if o == "closed"));
    }

    #[test]
    fn a_probe_card_is_never_decided_from_facts() {
        assert_eq!(
            decide(&case("probe:x-done"), &facts("a", None), T0),
            Settled::Holds
        );
    }

    /// An engine whose outside reads and probe runs are scripted.
    #[derive(Debug, Default)]
    struct FakeOps {
        probes: Mutex<VecDeque<ProbeRun>>,
        trunk: Mutex<Option<ChecksVerdict>>,
        trunk_reads: Mutex<usize>,
        pr_checks: Mutex<Option<(PrState, Option<ChecksVerdict>)>>,
        pr_checks_reads: Mutex<Vec<String>>,
        online: Mutex<bool>,
        /// What every session's agent runs of its own; none fails the read.
        jobs: Mutex<Option<LocalJobs>>,
        /// Whether every overlord commit is live; none panics on a read.
        live: Mutex<Option<bool>>,
        /// The first release containing any commit, as GitHub would answer.
        first_release: Mutex<FirstRelease>,
        release_reads: Mutex<usize>,
    }

    impl EngineOps for FakeOps {
        fn commit_checks<'a>(
            &'a self,
            _: &'a Swarm,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, ChecksVerdict> {
            Box::pin(async move {
                *self.trunk_reads.lock().unwrap() += 1;
                Ok(self.trunk.lock().unwrap().clone().unwrap())
            })
        }
        fn run_status<'a>(
            &'a self,
            _: &'a Swarm,
            _: &'a str,
            _: &'a str,
            _: u64,
        ) -> BoxFuture<'a, RunStatus> {
            Box::pin(async { panic!("no run read here") })
        }
        fn pr_state<'a>(
            &'a self,
            _: &'a Swarm,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, (PrState, Option<String>)> {
            Box::pin(async { panic!("no pull request read here") })
        }
        fn pr_checks<'a>(
            &'a self,
            _: &'a Swarm,
            _: &'a str,
            url: &'a str,
        ) -> BoxFuture<'a, (PrState, Option<ChecksVerdict>)> {
            let url = url.to_owned();
            Box::pin(async move {
                self.pr_checks_reads.lock().unwrap().push(url);
                self.pr_checks
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or_else(|| Error::Unavailable("GitHub does not answer".to_owned()))
            })
        }
        fn sha_live<'a>(&'a self, _: &'a Swarm, _: &'a str) -> BoxFuture<'a, Option<bool>> {
            Box::pin(async move {
                Ok(Some(
                    self.live.lock().unwrap().expect("no commit read here"),
                ))
            })
        }
        fn first_release<'a>(&'a self, _: &'a Swarm, _: &'a str) -> BoxFuture<'a, FirstRelease> {
            Box::pin(async move {
                *self.release_reads.lock().unwrap() += 1;
                Ok(self.first_release.lock().unwrap().clone())
            })
        }
        fn node_online(&self, _: &str) -> bool {
            *self.online.lock().unwrap()
        }
        fn local_jobs<'a>(&'a self, _: &'a Swarm, _: &'a str) -> BoxFuture<'a, LocalJobs> {
            Box::pin(async move {
                self.jobs
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or_else(|| Error::Unavailable("the agent does not answer".to_owned()))
            })
        }
        fn probe<'a>(
            &'a self,
            _: &'a Swarm,
            _: &'a str,
            _: &'a BlockerRow,
            _: &'a Condition,
            _: u32,
        ) -> BoxFuture<'a, ProbeRun> {
            Box::pin(async move { Ok(self.probes.lock().unwrap().pop_front().unwrap()) })
        }
    }

    fn card(fx: &Fixture, slug: &str, name: &str, target: Option<&str>) -> i64 {
        blockers::raise(
            &fx.db(),
            KEY,
            &NewBlocker {
                slug,
                kind: BlockerKind::Wait,
                name,
                target,
                prose: "waiting",
                detail: None,
                owner: None,
                raised_by: "Ann",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap()
        .0
    }

    fn row(fx: &Fixture, id: i64) -> BlockerRow {
        blockers::get(&fx.db(), KEY, id).unwrap().unwrap()
    }

    async fn round(fx: &Fixture, ops: &FakeOps, memory: &mut Memory, at: f64) {
        fx.clock
            .advance(std::time::Duration::from_secs_f64(at - fx.swarm.now()));
        settle_all(&fx.swarm, ops, memory, at).await;
        wake::DispatchPool::default().tick_and_join(&fx.swarm).await;
    }

    fn pending_checks_on_a(fx: &Fixture) -> i64 {
        use crate::store::task_link_checks::record;
        use overlord_core::github::{CheckRead, CheckState, CiCheck};
        let db = fx.db();
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'a', 'o/r', 7, 'open', 'branch', 0)",
                params![KEY],
            )
            .unwrap();
        let id = db.conn().last_insert_rowid();
        let read = CheckRead {
            check: CiCheck {
                name: "ci".to_owned(),
                url: String::new(),
            },
            state: CheckState::Pending,
            queued: false,
            started: None,
            finished: None,
        };
        record(
            &db,
            KEY,
            id,
            "1111111111111111111111111111111111111111",
            &[read],
            T0,
        )
        .unwrap();
        id
    }

    #[tokio::test]
    async fn a_ticket_waiting_on_its_checks_gets_one_derived_card_that_ends_when_they_finish() {
        let fx = Fixture::new();
        let link = pending_checks_on_a(&fx);
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        let open = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        assert_eq!(open.len(), 1, "opened once, never twice: {open:?}");
        assert_eq!(open[0].name, "pr-checks-done");
        assert_eq!(open[0].raised_by, "overlord");
        assert!(fx.sent().is_empty());
        // The checks pass: the card ends and Ann is told once.
        fx.db()
            .conn()
            .execute(
                "UPDATE task_link_checks SET state='pass' WHERE workspace=?1 AND link_id=?2",
                params![KEY, link],
            )
            .unwrap();
        round(&fx, &ops, &mut memory, T0 + 30.0).await;
        round(&fx, &ops, &mut memory, T0 + 40.0).await;
        let done = row(&fx, open[0].id);
        assert_eq!(done.outcome.as_deref(), Some("passed"), "{done:?}");
        assert_eq!(done.cleared_by.as_deref(), Some("overlord"));
        assert!(done.woken_ts.is_some());
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "Ann");
        assert!(
            sent[0].1.starts_with(&format!(
                "[a] B{} wait-pr-checks-done ended: passed",
                done.id
            )),
            "{}",
            sent[0].1
        );
    }

    #[tokio::test]
    async fn a_checks_card_reads_the_link_of_its_own_repository_when_another_shares_the_number() {
        let fx = Fixture::new();
        // `o/web#7`, older and green, would end the card if the number alone chose the link.
        fx.db()
            .conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'a', 'o/web', 7, 'open', 'branch', 0)",
                params![KEY],
            )
            .unwrap();
        let web = fx.db().conn().last_insert_rowid();
        crate::store::task_link_checks::record(
            &fx.db(),
            KEY,
            web,
            "2222222222222222222222222222222222222222",
            &[overlord_core::github::CheckRead {
                check: overlord_core::github::CiCheck {
                    name: "ci".to_owned(),
                    url: String::new(),
                },
                state: overlord_core::github::CheckState::Pass,
                queued: false,
                started: None,
                finished: None,
            }],
            T0,
        )
        .unwrap();
        pending_checks_on_a(&fx);
        let id = card(
            &fx,
            "a",
            "pr-checks-done",
            Some("https://github.com/o/r/pull/7"),
        );
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(row(&fx, id).cleared_ts, None, "o/r#7 is still pending");
    }

    /// Regression for B1774 (`release-after-inflight` on PR #439): a `pr-checks-done` wait targeting a pull request
    /// that is not in the ticket's `task_links` (e.g. a release PR opened by a bot, or mixed-case owner/repo URL)
    /// must poll GitHub directly, record its `checks` and `next_ts`, and wake the holder as soon as checks finish.
    #[tokio::test]
    async fn pr_checks_done_polls_github_when_unlinked_and_wakes_for_mixed_case_urls() {
        for url in [
            "https://github.com/les-sherpas/overlord/pull/439",
            "https://github.com/Les-Sherpas/overlord/pull/439",
        ] {
            let fx = Fixture::new();
            let id = card(&fx, "a", "pr-checks-done", Some(url));
            let ops = FakeOps::default();
            *ops.pr_checks.lock().unwrap() = Some((PrState::Open, Some(ChecksVerdict::Pending)));
            let mut memory = Memory::default();
            // Round 1: polls GitHub, records checks=1 and next_ts = now + 60s, holds while pending.
            round(&fx, &ops, &mut memory, T0 + 10.0).await;
            let mid = row(&fx, id);
            assert_eq!(mid.cleared_ts, None, "pending checks hold: {url}");
            assert_eq!(mid.checks, 1, "check count recorded: {url}");
            assert_eq!(
                mid.next_ts,
                Some(T0 + 10.0 + NETWORK_TTL_SECONDS),
                "next_ts scheduled: {url}"
            );
            assert_eq!(ops.pr_checks_reads.lock().unwrap().as_slice(), [url]);
            // Inside NETWORK_TTL_SECONDS: does not re-hit GitHub and does not falsely bump checks.
            round(&fx, &ops, &mut memory, T0 + 30.0).await;
            assert_eq!(ops.pr_checks_reads.lock().unwrap().len(), 1);
            assert_eq!(
                row(&fx, id).checks,
                1,
                "throttled skip does not bump checks"
            );
            // Checks finish green: next round after TTL reads Passed, clears the card, and wakes Ann once.
            *ops.pr_checks.lock().unwrap() = Some((PrState::Open, Some(ChecksVerdict::Passed)));
            round(&fx, &ops, &mut memory, T0 + 75.0).await;
            let done = row(&fx, id);
            assert_eq!(done.outcome.as_deref(), Some("passed"), "{url}: {done:?}");
            assert_eq!(done.cleared_by.as_deref(), Some("overlord"));
            assert!(done.woken_ts.is_some());
            assert_eq!(ops.pr_checks_reads.lock().unwrap().len(), 2);
            let sent = fx.sent();
            assert_eq!(sent.len(), 1, "{url}: {sent:?}");
            assert_eq!(sent[0].0, "Ann");
            assert!(
                sent[0]
                    .1
                    .starts_with(&format!("[a] B{id} wait-pr-checks-done ended: passed")),
                "{}",
                sent[0].1
            );
        }
    }

    #[tokio::test]
    async fn failed_pr_check_reads_respect_the_poll_interval_with_multiple_workspaces() {
        let fx = Fixture::new();
        crate::store::workspaces::init_workspace(
            &fx.db(),
            "/test/other-workspace",
            "OtherLead",
            T0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        let id = card(
            &fx,
            "a",
            "pr-checks-done",
            Some("https://github.com/o/r/pull/7"),
        );
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0).await;
        assert_eq!(
            row(&fx, id).checks,
            0,
            "an unavailable read is not an evaluation"
        );
        *ops.pr_checks.lock().unwrap() = Some((PrState::Open, Some(ChecksVerdict::Pending)));
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert_eq!(ops.pr_checks_reads.lock().unwrap().len(), 1);
        round(&fx, &ops, &mut memory, T0 + NETWORK_TTL_SECONDS).await;
        assert_eq!(row(&fx, id).checks, 1);
        *ops.pr_checks.lock().unwrap() = Some((PrState::Open, Some(ChecksVerdict::Passed)));
        round(&fx, &ops, &mut memory, T0 + NETWORK_TTL_SECONDS + 1.0).await;
        assert_eq!(
            row(&fx, id).cleared_ts,
            None,
            "another workspace cannot reset the poll interval"
        );
        round(&fx, &ops, &mut memory, T0 + 2.0 * NETWORK_TTL_SECONDS).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("passed"));
    }

    #[tokio::test]
    async fn pr_checks_done_with_mixed_case_target_matches_lowercased_task_link() {
        let fx = Fixture::new();
        let link = pending_checks_on_a(&fx);
        let id = card(
            &fx,
            "a",
            "pr-checks-done",
            Some("https://github.com/O/R/pull/7"),
        );
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(row(&fx, id).cleared_ts, None);
        assert_eq!(row(&fx, id).checks, 1);
        assert!(
            ops.pr_checks_reads.lock().unwrap().is_empty(),
            "linked PR reads from task_links, not network"
        );
        fx.db()
            .conn()
            .execute(
                "UPDATE task_link_checks SET state='pass' WHERE workspace=?1 AND link_id=?2",
                params![KEY, link],
            )
            .unwrap();
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        let done = row(&fx, id);
        assert_eq!(done.outcome.as_deref(), Some("passed"));
        assert_eq!(fx.sent().len(), 1);
    }

    #[tokio::test]
    async fn pr_checks_done_on_unlinked_pr_ends_merged_or_failed() {
        for (state, checks, expected) in [
            (PrState::Merged, Some(ChecksVerdict::Pending), "merged"),
            (PrState::Closed, None, "closed"),
            (
                PrState::Open,
                Some(ChecksVerdict::Failed("pr / rust".to_owned())),
                "failed",
            ),
        ] {
            let fx = Fixture::new();
            let id = card(
                &fx,
                "a",
                "pr-checks-done",
                Some("https://github.com/Les-Sherpas/overlord/pull/439"),
            );
            let ops = FakeOps::default();
            *ops.pr_checks.lock().unwrap() = Some((state, checks));
            round(&fx, &ops, &mut Memory::default(), T0 + 10.0).await;
            let done = row(&fx, id);
            assert_eq!(done.outcome.as_deref(), Some(expected), "{done:?}");
            assert_eq!(fx.sent().len(), 1);
        }
    }

    #[tokio::test]
    async fn a_merge_card_ends_expired_when_its_slots_call_runs_out() {
        use crate::merge::slots::{NewOrder, Size, order};
        let fx = Fixture::new();
        order(
            &fx.db(),
            KEY,
            &NewOrder {
                repo: "o/r",
                repo_id: None,
                base: "main",
                default_base: "main",
                slug: "a",
                session: "Ann",
                branch: "feat/a",
                areas: &[],
                size: Size::Small,
                eta_minutes: Some(30),
                depends: &[],
                note: None,
            },
            T0,
        )
        .unwrap();
        let id = card(&fx, "a", "pr-merged", None);
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(
            row(&fx, id).cleared_ts,
            None,
            "an ordered slot holds the card"
        );
        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET state='expired' WHERE workspace=?1 AND slug='a'",
                params![KEY],
            )
            .unwrap();
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("expired"));
        assert_eq!(fx.sent().len(), 1);
    }

    /// A derived merge wait stops covering the ticket when a new head needs the owner's review.
    #[tokio::test]
    async fn a_new_head_without_owner_review_ends_its_merge_wait() {
        use crate::tests::slot_support::{ReadySlot, ready_slot};
        const SHA: &str = "1111111111111111111111111111111111111111";
        let fx = Fixture::new();
        let slot = ready_slot(
            &fx.db(),
            KEY,
            &ReadySlot {
                repo: "o/r",
                base: "main",
                pr: 10,
                slug: "a",
                session: "Ann",
                head: SHA,
            },
            T0,
        );
        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        crate::merge::slots::record_self_review(
            &fx.db(),
            KEY,
            &slot,
            &crate::merge::slots::NewSelfReview {
                sha: SHA,
                tool: crate::merge::slots::ReviewTool::OmpReview,
                findings: 0,
                summary: "reviewed original head",
                session: "Ann",
            },
            T0,
        )
        .unwrap();
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        let open = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        assert_eq!(open.len(), 1, "{open:?}");
        let card = &open[0];
        assert_eq!(
            (card.name.as_str(), card.raised_by.as_str()),
            ("pr-merged", "overlord")
        );
        assert!(
            crate::idleness::records::covered(&fx.db(), KEY, "a", Some("Ann"), T0 + 10.0)
                .unwrap()
                .declared(),
            "the reviewed head can move without the holder"
        );

        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET head_sha=?1 WHERE workspace=?2 AND slot_no=?3",
                params![
                    "2222222222222222222222222222222222222222",
                    KEY,
                    slot.slot_no
                ],
            )
            .unwrap();
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        round(&fx, &ops, &mut memory, T0 + 30.0).await;
        let ended = row(&fx, card.id);
        assert_eq!(ended.outcome.as_deref(), Some("cant-hold"), "{ended:?}");
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "its holder is told once: {sent:?}");
        assert!(
            sent[0].1.contains("no owner review on 2222222"),
            "{}",
            sent[0].1
        );
        assert!(
            blockers::open_of(&fx.db(), KEY, "a").unwrap().is_empty(),
            "the card is not raised again"
        );
        let stop =
            crate::idleness::records::covered(&fx.db(), KEY, "a", Some("Ann"), T0 + 30.0).unwrap();
        assert!(!stop.declared(), "{stop:?}");
    }

    #[tokio::test]
    async fn stale_merge_wait_ends_but_the_attached_heads_running_ci_has_its_own_wait_and_wake() {
        use crate::merge::ci::{record_ci, rollup_of};
        use crate::tests::slot_support::{ReadySlot, ready_slot};

        const SHA: &str = "1111111111111111111111111111111111111111";
        let fx = Fixture::new();
        let slot = ready_slot(
            &fx.db(),
            KEY,
            &ReadySlot {
                repo: "o/r",
                base: "main",
                pr: 10,
                slug: "a",
                session: "Ann",
                head: SHA,
            },
            T0,
        );
        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        // The latest link is a different, red PR. The wait still follows the attached slot's own CI.
        link(&fx, 11, "open");
        let other = crate::store::task_links::link_of_pr(&fx.db(), KEY, "o/r", 11, None)
            .unwrap()
            .unwrap();
        crate::store::task_link_checks::record(
            &fx.db(),
            KEY,
            other,
            "3333333333333333333333333333333333333333",
            &[overlord_core::github::CheckRead {
                check: overlord_core::github::CiCheck {
                    name: "test".to_owned(),
                    url: String::new(),
                },
                state: overlord_core::github::CheckState::Fail,
                queued: false,
                started: None,
                finished: None,
            }],
            T0,
        )
        .unwrap();
        let rollup = rollup_of(&[], &["test"]);
        let covered =
            |at| crate::idleness::records::covered(&fx.db(), KEY, "a", Some("Ann"), at).unwrap();
        record_ci(
            &fx.db(),
            KEY,
            slot.slot_no,
            "2222222222222222222222222222222222222222",
            &rollup,
            T0 - 1.0,
        )
        .unwrap();
        assert!(!covered(T0).declared(), "a stale rollup is not a CI wait");
        record_ci(&fx.db(), KEY, slot.slot_no, SHA, &rollup, T0).unwrap();
        let wait = crate::swarm::waiting_on::waiting_on_one(&fx.db(), KEY, "a", T0)
            .unwrap()
            .unwrap();
        assert_eq!(
            (wait.kind, wait.text.as_str()),
            (WaitingKind::CiRunning, "CI running · #10")
        );
        assert!(covered(T0).declared());

        let url = "https://github.com/o/r/pull/10";
        let previous = card(&fx, "a", "pr-merged", Some(url));
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert_eq!(row(&fx, previous).outcome.as_deref(), Some("cant-hold"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].1.contains("CI is still running"), "{sent:?}");
        crate::merge::slots::record_self_review(
            &fx.db(),
            KEY,
            &slot,
            &crate::merge::slots::NewSelfReview {
                sha: SHA,
                tool: crate::merge::slots::ReviewTool::Ocr,
                findings: 0,
                summary: "clean on the attached head",
                session: "Ann",
            },
            T0 + 1.5,
        )
        .unwrap();

        round(&fx, &ops, &mut memory, T0 + 2.0).await;
        let open = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(
            (open[0].name.as_str(), open[0].target.as_deref()),
            ("pr-checks-done", Some(url))
        );
        let link = crate::store::task_links::link_of_slot(&fx.db(), KEY, slot.slot_no)
            .unwrap()
            .unwrap();
        fx.db()
            .conn()
            .execute(
                "UPDATE task_link_checks SET state='pass' WHERE workspace=?1 AND link_id=?2",
                params![KEY, link],
            )
            .unwrap();

        round(&fx, &ops, &mut memory, T0 + 3.0).await;
        assert_eq!(row(&fx, open[0].id).outcome.as_deref(), Some("passed"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[1].0, "Ann");
        assert!(
            sent[1].1.contains("wait-pr-checks-done ended: passed"),
            "{sent:?}"
        );
        assert!(
            !covered(T0 + 3.0).declared(),
            "finished CI must not cover a stop"
        );
    }

    #[tokio::test]
    async fn moving_the_attached_head_ends_its_old_ci_wait_before_the_new_review() {
        use crate::merge::ci::{record_ci, rollup_of};
        use crate::tests::slot_support::{ReadySlot, ready_slot};

        const SHA: &str = "1111111111111111111111111111111111111111";
        let fx = Fixture::new();
        let slot = ready_slot(
            &fx.db(),
            KEY,
            &ReadySlot {
                repo: "o/r",
                base: "main",
                pr: 10,
                slug: "a",
                session: "Ann",
                head: SHA,
            },
            T0,
        );
        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        record_ci(
            &fx.db(),
            KEY,
            slot.slot_no,
            SHA,
            &rollup_of(&[], &["test"]),
            T0,
        )
        .unwrap();
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        let open = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        let [card] = open.as_slice() else {
            panic!("expected one CI card: {open:?}")
        };
        assert_eq!(card.name, "pr-checks-done");
        let wait_id = card.id;

        fx.db()
            .conn()
            .execute(
                "UPDATE merge_slot SET state='preparing', head_sha='2222222222222222222222222222222222222222'
                  WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        let stop = covered(&fx.db(), KEY, "a", Some("Ann"), T0 + 2.0).unwrap();
        assert!(!stop.declared(), "{stop:?}");
        let wait = crate::swarm::waiting_on::waiting_on_one(&fx.db(), KEY, "a", T0 + 2.0)
            .unwrap()
            .unwrap();
        assert_eq!(wait.kind, WaitingKind::MergeNeedsReview);
        record_ci(
            &fx.db(),
            KEY,
            slot.slot_no,
            "2222222222222222222222222222222222222222",
            &rollup_of(&[], &["test"]),
            T0 + 2.0,
        )
        .unwrap();
        round(&fx, &ops, &mut memory, T0 + 2.0).await;
        assert_eq!(row(&fx, wait_id).outcome.as_deref(), Some("head-moved"));
        let open = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        let [replacement] = open.as_slice() else {
            panic!("expected replacement CI card: {open:?}")
        };
        assert_ne!(replacement.id, wait_id);
        assert_eq!(
            replacement.target.as_deref(),
            Some("https://github.com/o/r/pull/10")
        );
        assert!(
            fx.sent()
                .iter()
                .any(|(_, text)| text.contains("The attached head changed"))
        );
    }

    #[test]
    fn an_explicit_pr_wait_is_not_limited_to_the_automatically_selected_head() {
        let fx = Fixture::new();
        let url = "https://github.com/o/r/pull/10";
        let derived = NewBlocker {
            slug: "a",
            kind: BlockerKind::Wait,
            name: "pr-checks-done",
            target: Some(url),
            prose: "checks run on the attached head",
            detail: Some("1:1111111111111111111111111111111111111111"),
            owner: None,
            raised_by: "overlord",
            next_ts: None,
            every_s: None,
        };
        let (auto, _) = blockers::raise(&fx.db(), KEY, &derived, T0).unwrap();
        let automatic = row(&fx, auto);
        assert!(attached_ci_wait_superseded(&fx.db(), KEY, &automatic).unwrap());
        // The declaring session can have the same display name as the daemon.
        let pr_wait = NewBlocker {
            detail: None,
            prose: "follow the PR",
            ..derived
        };
        assert_eq!(
            blockers::raise(&fx.db(), KEY, &pr_wait, T0 + 1.0).unwrap(),
            (auto, false)
        );
        let explicit = row(&fx, auto);
        assert_eq!(explicit.prose, "follow the PR");
        assert!(!attached_ci_wait_superseded(&fx.db(), KEY, &explicit).unwrap());
    }

    /// Ticket `a`'s link to `o/r#<pr>` in `state`.
    fn link(fx: &Fixture, pr: i64, state: &str) {
        fx.db()
            .conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'a', 'o/r', ?2, ?3, 'branch', 0)
                 ON CONFLICT (workspace, repo, pr) WHERE pr IS NOT NULL DO UPDATE SET state=?3",
                params![KEY, pr, state],
            )
            .unwrap();
    }

    #[tokio::test]
    async fn a_merge_card_on_one_pull_request_ends_when_it_merges_though_the_ticket_has_others_open()
     {
        let fx = Fixture::new();
        link(&fx, 7, "open");
        link(&fx, 8, "open");
        let id = card(&fx, "a", "pr-merged", Some("https://github.com/o/r/pull/7"));
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(row(&fx, id).cleared_ts, None);
        link(&fx, 7, "merged");
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        round(&fx, &ops, &mut memory, T0 + 30.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("merged"));
        assert!(
            blockers::open_all(&fx.db(), KEY)
                .unwrap()
                .iter()
                .all(|c| c.id != id)
        );
        assert_eq!(fx.sent().len(), 1, "{:?}", fx.sent());
    }

    #[tokio::test]
    async fn a_merge_card_whose_pull_request_closed_unmerged_ends_as_it_can_no_longer_hold() {
        let fx = Fixture::new();
        link(&fx, 7, "closed");
        let id = card(&fx, "a", "pr-merged", None);
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("cant-hold"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(
            sent[0].1.contains("closed without merging"),
            "{}",
            sent[0].1
        );
    }

    #[tokio::test]
    async fn an_outside_pull_request_the_store_knows_merged_ends_its_card_without_reading_github() {
        let fx = Fixture::new();
        link(&fx, 9, "merged");
        // `FakeOps::pr_state` panics: the store alone ends the card, every round, with no TTL in the way.
        let id = card(
            &fx,
            "b",
            "outside-pr-merged",
            Some("https://github.com/O/R/pull/9"),
        );
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("merged"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "Bob");
    }

    #[tokio::test]
    async fn wake_tells_the_holder_once_and_records_it() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "node-online", Some("laptop"));
        blockers::clear(&fx.db(), KEY, id, "overlord", "online", T0).unwrap();
        let cleared = row(&fx, id);
        wake(
            &fx.swarm,
            KEY,
            &cleared,
            "online",
            Some("laptop is back"),
            T0 + 1.0,
        )
        .await;
        let sent = fx.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "Ann");
        assert!(
            sent[0]
                .1
                .starts_with(&format!("[a] B{id} wait-node-online ended: online"))
        );
        assert!(sent[0].1.contains("laptop is back"));
        assert_eq!(row(&fx, id).woken_ts, Some(T0 + 1.0));
    }

    #[tokio::test]
    async fn an_outside_read_is_throttled_to_one_per_card_per_minute() {
        let fx = Fixture::new();
        fx.db()
            .conn()
            .execute(
                "UPDATE task_links SET merge_sha=NULL WHERE workspace=?1",
                params![KEY],
            )
            .unwrap();
        fx.db()
            .conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts, merge_sha)
                 VALUES (?1, 'a', 'o/r', 7, 'merged', 'branch', 0, '2222222222222222222222222222222222222222')",
                params![KEY],
            )
            .unwrap();
        let id = card(
            &fx,
            "a",
            "trunk-checks-done",
            Some("https://github.com/o/r/pull/7"),
        );
        let ops = FakeOps::default();
        *ops.trunk.lock().unwrap() = Some(ChecksVerdict::Pending);
        let mut memory = Memory::default();
        for at in [10.0, 20.0, 69.0] {
            round(&fx, &ops, &mut memory, T0 + at).await;
        }
        assert_eq!(*ops.trunk_reads.lock().unwrap(), 1);
        *ops.trunk.lock().unwrap() = Some(ChecksVerdict::Failed("rust".into()));
        round(&fx, &ops, &mut memory, T0 + 71.0).await;
        assert_eq!(*ops.trunk_reads.lock().unwrap(), 2);
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("failed"));
        assert_eq!(fx.sent().len(), 1);
    }

    #[tokio::test]
    async fn a_datetime_card_is_not_looked_at_before_its_next_ts() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "datetime-reached", Some("2026-12-17T00:00+00:00"));
        fx.db()
            .conn()
            .execute(
                "UPDATE blockers SET next_ts=?1 WHERE id=?2",
                params![T0 + 100.0, id],
            )
            .unwrap();
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 50.0).await;
        assert!(row(&fx, id).cleared_ts.is_none());
        round(&fx, &ops, &mut memory, T0 + 150.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("reached"));
    }

    #[tokio::test]
    async fn a_timeout_card_ends_when_its_delay_elapses_and_wakes_its_holder_once() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "timeout", Some("10m"));
        fx.db()
            .conn()
            .execute(
                "UPDATE blockers SET next_ts=?1 WHERE id=?2",
                params![T0 + 600.0, id],
            )
            .unwrap();
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 599.0).await;
        assert!(row(&fx, id).cleared_ts.is_none(), "not before its delay");
        assert!(fx.sent().is_empty());
        round(&fx, &ops, &mut memory, T0 + 600.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("elapsed"));
        round(&fx, &ops, &mut memory, T0 + 700.0).await;
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "woken once: {sent:?}");
        assert_eq!(sent[0].0, "Ann");
        assert!(
            sent[0]
                .1
                .starts_with(&format!("[a] B{id} wait-timeout ended: elapsed")),
            "{}",
            sent[0].1
        );
    }

    fn propose_probe(fx: &Fixture, name: &str) {
        let new = blockers::NewProbe {
            name,
            title: "A title",
            description: "d",
            script: "#!/bin/bash\nexit 1",
            params: &[],
        };
        blockers::put_probe(&fx.db(), KEY, &new, "Ann", T0).unwrap();
    }

    fn store_probe(fx: &Fixture, name: &str) {
        propose_probe(fx, name);
        assert!(blockers::review_probe(&fx.db(), KEY, name, true, None, "Rex", T0).unwrap());
    }

    fn probe_card(fx: &Fixture, name: &str) -> i64 {
        let id = card(fx, "a", &format!("probe:{name}"), Some(name));
        fx.db()
            .conn()
            .execute(
                "UPDATE blockers SET next_ts=?1, every_s=300 WHERE id=?2",
                params![T0, id],
            )
            .unwrap();
        id
    }

    fn wake_state(fx: &Fixture, id: i64) -> Option<String> {
        use rusqlite::OptionalExtension as _;
        fx.db()
            .conn()
            .query_row(
                "SELECT state FROM task_link_wakes WHERE card_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
    }

    #[tokio::test]
    async fn native_and_ordinary_probe_settlements_survive_restart_before_dispatch() {
        let fx = Fixture::persistent();
        fx.db()
            .conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?1, 'overlord', 'worker', ?2)",
                (KEY, T0),
            )
            .unwrap();
        tickets::assign(&fx.db(), KEY, "b", "overlord", T0).unwrap();
        let native = card(&fx, "b", "node-online", Some("laptop"));
        store_probe(&fx, "skill-published");
        let probe = probe_card(&fx, "skill-published");
        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        ops.probes
            .lock()
            .unwrap()
            .push_back(ProbeRun::Held("1.3 is out".into()));
        let mut memory = Memory::default();

        settle_all(&fx.swarm, &ops, &mut memory, T0).await;
        assert!(fx.sent().is_empty());
        for (id, outcome) in [(native, "online"), (probe, "held")] {
            assert_eq!(row(&fx, id).outcome.as_deref(), Some(outcome));
            assert_eq!(wake_state(&fx, id).as_deref(), Some("pending"));
            assert_eq!(row(&fx, id).woken_ts, None);
        }

        fx.reopen_db();
        let mut reboot = wake::DispatchPool::default();
        reboot.tick_and_join(&fx.swarm).await;
        reboot.tick_and_join(&fx.swarm).await;
        let sent = fx.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent.iter().any(|(holder, text)| {
            holder == "overlord"
                && text.starts_with(&format!("[b] B{native} wait-node-online ended: online"))
        }));
        assert!(sent.iter().any(|(holder, text)| {
            holder == "Ann"
                && text.starts_with(&format!("[a] B{probe} wait-skill-published ended: held"))
                && text.contains("1.3 is out")
                && !text.contains("subject_close")
        }));
        for id in [native, probe] {
            assert_eq!(wake_state(&fx, id).as_deref(), Some("accepted"));
            assert_eq!(row(&fx, id).woken_ts, Some(T0));
        }
        assert!(!tickets::needs_handoff_close(&fx.db(), KEY, "a").unwrap());
    }

    #[tokio::test]
    async fn the_blockers_pass_dispatches_a_new_normal_wake_without_a_second_tick() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "node-online", Some("laptop"));
        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        let mut pass = BlockersPass::with_ops(Arc::new(ops));
        crate::daemon::events::in_round(pass.run(&fx.swarm))
            .await
            .unwrap();
        pass.wakes.join().await;
        assert_eq!(wake_state(&fx, id).as_deref(), Some("accepted"));
        assert_eq!(fx.sent().len(), 1);
    }

    #[tokio::test]
    async fn a_temporarily_unaddressable_holder_has_a_visible_unsent_wake_without_replay() {
        use crate::daemon::events::{DaemonEvent, drain, in_round};

        for gone_before_settlement in [false, true] {
            let fx = Fixture::new();
            let id = card(&fx, "a", "node-online", Some("laptop"));
            let ops = FakeOps::default();
            *ops.online.lock().unwrap() = true;
            if gone_before_settlement {
                crate::store::sessions::record_pane_read(&fx.db(), KEY, "Ann", true, T0).unwrap();
            }
            let mut memory = Memory::default();
            settle_all(&fx.swarm, &ops, &mut memory, T0).await;
            assert_eq!(wake_state(&fx, id).as_deref(), Some("pending"));
            if !gone_before_settlement {
                crate::store::sessions::record_pane_read(&fx.db(), KEY, "Ann", true, T0).unwrap();
            }
            drain(&fx.db()).unwrap();
            let mut wakes = wake::DispatchPool::default();
            in_round(async { wakes.schedule(&fx.swarm).unwrap() }).await;
            wakes.join().await;
            assert_eq!(wake_state(&fx, id).as_deref(), Some("ineligible"));
            assert_eq!(drain(&fx.db()).unwrap(), [DaemonEvent::BlockerMoved]);
            settle_all(&fx.swarm, &ops, &mut memory, T0).await;
            let [alert]: [BlockerRow; 1] = blockers::open_of(&fx.db(), KEY, "a")
                .unwrap()
                .try_into()
                .unwrap();
            assert!(alert.prose.contains(&format!(
                "B{id} ended, but its wake could not be dispatched"
            )));
            fx.db()
                .conn()
                .execute(
                    "UPDATE sessions SET retired_ts=?2 WHERE workspace=?1 AND name='Ann'",
                    (KEY, T0),
                )
                .unwrap();
            round(&fx, &ops, &mut memory, T0 + 1.0).await;
            assert!(row(&fx, alert.id).cleared_ts.is_none());
            fx.db()
                .conn()
                .execute(
                    "UPDATE sessions SET retired_ts=NULL WHERE workspace=?1 AND name='Ann'",
                    [KEY],
                )
                .unwrap();
            crate::store::sessions::record_pane_read(&fx.db(), KEY, "Ann", false, T0).unwrap();
            round(&fx, &ops, &mut memory, T0 + 2.0).await;
            assert!(row(&fx, alert.id).cleared_ts.is_none());
            assert!(fx.sent().is_empty());
        }
    }

    #[tokio::test]
    async fn ordinary_settlement_never_delivers_to_a_closed_or_reassigned_recipient() {
        let fx = Fixture::new();
        let will_close = card(&fx, "b", "node-online", Some("laptop"));
        let will_move = card(&fx, "a", "node-online", Some("laptop"));
        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        settle_all(&fx.swarm, &ops, &mut Memory::default(), T0).await;

        let claimed = wake::claim(&fx.db(), will_move, &fx.clock)
            .unwrap()
            .unwrap();
        assert!(
            wake::claim(&fx.db(), will_move, &fx.clock)
                .unwrap()
                .is_none()
        );
        tickets::close(&fx.db(), KEY, "b", "Bob", "closed by Bob", T0).unwrap();
        tickets::assign(&fx.db(), KEY, "a", "Bob", T0).unwrap();

        assert!(
            wake::deliver(&fx.swarm.db, &fx.clock, fx.told.as_ref(), claimed)
                .await
                .unwrap()
                .is_none()
        );
        wake::DispatchPool::default().tick_and_join(&fx.swarm).await;
        assert!(fx.sent().is_empty());
        for id in [will_close, will_move] {
            assert_eq!(wake_state(&fx, id).as_deref(), Some("ineligible"));
            assert_eq!(row(&fx, id).woken_ts, None);
        }
    }

    #[tokio::test]
    async fn ordinary_settlement_rejects_an_evaluation_from_an_old_assignment() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "node-online", Some("laptop"));
        let evaluated = blockers::wait_generation(&fx.db(), KEY, "a")
            .unwrap()
            .unwrap();
        tickets::assign(&fx.db(), KEY, "a", "Bob", T0).unwrap();
        assert!(
            !settle_with_notice(
                &fx.swarm,
                KEY,
                &row(&fx, id),
                &evaluated,
                "online",
                None,
                T0,
            )
            .await
            .unwrap()
        );
        assert_eq!(row(&fx, id).cleared_ts, None);
        assert_eq!(wake_state(&fx, id), None);

        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        round(&fx, &ops, &mut Memory::default(), T0 + 1.0).await;
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "Bob");
        assert_eq!(wake_state(&fx, id).as_deref(), Some("accepted"));
    }

    #[tokio::test]
    async fn source_close_and_historical_null_stamps_never_create_wait_wakes() {
        let fx = Fixture::new();
        let closing = card(&fx, "a", "node-online", Some("laptop"));
        let historical = card(&fx, "b", "node-online", Some("laptop"));
        blockers::clear(&fx.db(), KEY, historical, "overlord", "online", T0).unwrap();
        tickets::close(&fx.db(), KEY, "a", "Ann", "closed by Ann", T0).unwrap();

        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        round(&fx, &ops, &mut Memory::default(), T0 + 1.0).await;
        assert_eq!(row(&fx, closing).outcome.as_deref(), Some("ticket-closed"));
        assert!(fx.sent().is_empty());
        for id in [closing, historical] {
            assert_eq!(wake_state(&fx, id), None);
            assert_eq!(row(&fx, id).woken_ts, None);
        }
    }

    #[derive(Debug)]
    struct DropsWaitReceipt(Arc<crate::notice::RecordingNotify>);

    impl crate::notice::Notify for DropsWaitReceipt {
        fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                crate::notice::Notify::notify(self.0.as_ref(), session, text).await?;
                Err(Error::Unanswered(
                    "synthetic transport lost its receipt".into(),
                ))
            })
        }
    }

    #[tokio::test]
    async fn unsettled_receipts_surface_once_without_replaying_an_ambiguous_dispatch() {
        let mut fx = Fixture::persistent();
        fx.swarm.notify = Arc::new(DropsWaitReceipt(Arc::clone(&fx.told)));
        let lost_receipt = card(&fx, "a", "node-online", Some("laptop"));
        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert_eq!(
            wake_state(&fx, lost_receipt).as_deref(),
            Some("unconfirmed")
        );

        let abandoned = card(&fx, "a", "node-online", Some("other"));
        let never_sent = card(&fx, "b", "node-online", Some("laptop"));
        settle_all(&fx.swarm, &ops, &mut memory, T0 + 1.0).await;
        let claim = wake::claim(&fx.db(), abandoned, &fx.clock).unwrap();
        assert!(claim.is_some());
        // Lose the process between claim and send. A fresh process cannot prove that the send did not happen.
        fx.reopen_db();
        fx.clock.advance(std::time::Duration::from_secs(3601));
        let mut reboot = wake::DispatchPool::default();
        reboot.tick_and_join(&fx.swarm).await;
        settle_all(&fx.swarm, &ops, &mut memory, fx.swarm.now()).await;
        settle_all(&fx.swarm, &ops, &mut memory, fx.swarm.now()).await;

        let alerts: Vec<_> = blockers::open_all(&fx.db(), KEY)
            .unwrap()
            .into_iter()
            .filter(|card| card.name == "wait-wake-failed")
            .collect();
        assert_eq!(alerts.len(), 3, "{alerts:?}");
        for (id, state, prose) in [
            (lost_receipt, "unconfirmed", "was not confirmed"),
            (abandoned, "unconfirmed", "was not confirmed"),
            (never_sent, "expired", "expired before dispatch"),
        ] {
            assert_eq!(wake_state(&fx, id).as_deref(), Some(state));
            assert_eq!(row(&fx, id).woken_ts, None);
            let target = id.to_string();
            let alert = alerts
                .iter()
                .find(|c| c.target.as_deref() == Some(target.as_str()))
                .unwrap();
            assert!(alert.prose.contains(prose), "{alert:?}");
        }
        assert_eq!(fx.sent().len(), 1);
        assert!(fx.sent()[0].1.contains(&format!("B{lost_receipt} ")));

        tickets::assign(&fx.db(), KEY, "a", "Bob", fx.swarm.now()).unwrap();
        settle_all(&fx.swarm, &ops, &mut memory, fx.swarm.now()).await;
        let remaining: Vec<_> = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        assert!(remaining.iter().all(|c| c.name != "wait-wake-failed"));
    }

    #[tokio::test]
    async fn a_probe_card_moves_from_not_yet_to_held_and_wakes_once() {
        let fx = Fixture::new();
        store_probe(&fx, "skill-published");
        let id = probe_card(&fx, "skill-published");
        let ops = FakeOps::default();
        ops.probes.lock().unwrap().extend([
            ProbeRun::NotYet("still 1.2".into()),
            ProbeRun::NotYet("still 1.2".into()),
            ProbeRun::Held("1.3 is out".into()),
        ]);
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        let r = row(&fx, id);
        assert_eq!((r.checks, r.broken_runs), (1, 0));
        assert_eq!(r.detail.as_deref(), Some("still 1.2"));
        assert_eq!(r.next_ts, Some(T0 + 301.0));
        // Not due again yet: no run, so the queue keeps its next answer.
        round(&fx, &ops, &mut memory, T0 + 100.0).await;
        assert_eq!(ops.probes.lock().unwrap().len(), 2);
        round(&fx, &ops, &mut memory, T0 + 400.0).await;
        assert_eq!(row(&fx, id).checks, 2);
        assert!(fx.sent().is_empty());
        round(&fx, &ops, &mut memory, T0 + 800.0).await;
        round(&fx, &ops, &mut memory, T0 + 1200.0).await;
        let r = row(&fx, id);
        assert_eq!(r.outcome.as_deref(), Some("held"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].1.contains("wait-skill-published ended: held"));
        assert!(sent[0].1.contains("1.3 is out"));
    }

    #[tokio::test]
    async fn main_owned_managed_handoff_declares_the_stop_and_wakes_the_worker_on_result() {
        let fx = Fixture::new();
        let name = "synthetic-result-reported";
        store_probe(&fx, name);
        let case = format!("probe:{name}");
        let (id, _) = blockers::raise(
            &fx.db(),
            KEY,
            &NewBlocker {
                slug: "a",
                kind: BlockerKind::Parked,
                name: &case,
                target: Some(name),
                prose: "Waiting for the synthetic result",
                detail: None,
                owner: Some("Lead"),
                raised_by: "Lead",
                next_ts: Some(T0),
                every_s: Some(300.0),
            },
            T0,
        )
        .unwrap();
        let ops = FakeOps::default();
        ops.probes.lock().unwrap().extend([
            ProbeRun::NotYet("no result".into()),
            ProbeRun::Held("synthetic result recorded".into()),
        ]);
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert!(
            crate::idleness::records::covered(&fx.db(), KEY, "a", Some("Ann"), T0 + 1.0)
                .unwrap()
                .declared()
        );
        assert!(fx.sent().is_empty());
        init_workspace(&fx.db(), KEY, "Next", T0 + 2.0, &WorkspaceFields::default()).unwrap();
        round(&fx, &ops, &mut memory, T0 + 302.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("held"));
        assert!(
            !crate::idleness::records::covered(&fx.db(), KEY, "a", Some("Ann"), T0 + 302.0)
                .unwrap()
                .declared()
        );
        let sent = fx.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "Ann");
        assert!(sent[0].1.contains("synthetic result recorded"));
        assert!(sent[0].1.contains("close it with `subject_close`"));
        assert!(tickets::needs_handoff_close(&fx.db(), KEY, "a").unwrap());
    }

    #[tokio::test]
    async fn a_probe_broken_twice_in_a_row_tells_its_holder_to_fix_it_once() {
        let fx = Fixture::new();
        store_probe(&fx, "skill-published");
        let id = probe_card(&fx, "skill-published");
        let ops = FakeOps::default();
        ops.probes.lock().unwrap().extend([
            ProbeRun::Broken("exit 2: boom".into()),
            ProbeRun::Broken("exit 2: boom".into()),
            ProbeRun::Broken("exit 2: boom".into()),
        ]);
        let mut memory = Memory::default();
        for at in [1.0, 400.0] {
            round(&fx, &ops, &mut memory, T0 + at).await;
        }
        let r = row(&fx, id);
        assert_eq!(r.broken_runs, 2);
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(
            sent[0]
                .1
                .contains("condition skill-published is broken: exit 2: boom")
        );
        assert!(sent[0].1.contains("subject_block --case probe"));
        round(&fx, &ops, &mut memory, T0 + 800.0).await;
        assert_eq!(fx.sent().len(), 1, "told once per streak");
        assert!(row(&fx, id).cleared_ts.is_none());
    }

    #[tokio::test]
    async fn an_overlord_live_card_says_the_user_must_upgrade_and_to_which_release_then_stops_asking()
     {
        let fx = Fixture::new();
        crate::store::stored::store_value(
            &fx.db(),
            KEY,
            crate::vocab::USER_NAME_SETTING,
            "Loup",
            T0,
        )
        .unwrap();
        let id = card(&fx, "a", "overlord-live", Some("abc1234def"));
        let ops = FakeOps::default();
        *ops.live.lock().unwrap() = Some(false);
        *ops.first_release.lock().unwrap() = FirstRelease::NoneYet;
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert_eq!(
            row(&fx, id).prose,
            "Needs Loup to upgrade to a version containing abc1234 (no release contains it yet)"
        );
        *ops.first_release.lock().unwrap() = FirstRelease::Tag("v16.0.0".into());
        round(&fx, &ops, &mut memory, T0 + 100.0).await;
        assert_eq!(
            row(&fx, id).prose,
            "Needs Loup to upgrade to a version containing abc1234 (first release: v16.0.0)"
        );
        round(&fx, &ops, &mut memory, T0 + 200.0).await;
        assert_eq!(
            *ops.release_reads.lock().unwrap(),
            2,
            "a named release is not asked again"
        );
        let card_row = row(&fx, id);
        let json = super::super::json::blocker_card_json(&fx.db(), KEY, card_row, T0).unwrap();
        assert_eq!(json.owner.as_deref(), Some("user"), "the user's to act on");
        // The upgrade lands: the card ends.
        *ops.live.lock().unwrap() = Some(true);
        round(&fx, &ops, &mut memory, T0 + 300.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("live"));
    }

    #[tokio::test]
    async fn a_condition_that_names_nothing_or_can_no_longer_hold_ends_its_card_and_wakes_its_holder()
     {
        for (run, outcome, words) in [
            (
                ProbeRun::Missing("404 no such pull request".into()),
                "missing",
                "names something that does not exist: 404 no such pull request",
            ),
            (
                ProbeRun::Failed("closed without merging".into()),
                "failed",
                "can no longer hold: closed without merging",
            ),
        ] {
            let fx = Fixture::new();
            store_probe(&fx, "skill-published");
            let id = probe_card(&fx, "skill-published");
            let ops = FakeOps::default();
            ops.probes.lock().unwrap().push_back(run);
            round(&fx, &ops, &mut Memory::default(), T0 + 1.0).await;
            assert_eq!(row(&fx, id).outcome.as_deref(), Some(outcome));
            let sent = fx.sent();
            assert_eq!(sent.len(), 1, "{sent:?}");
            assert!(sent[0].1.contains(&format!("ended: {outcome}")), "{sent:?}");
            assert!(sent[0].1.contains(words), "{sent:?}");
        }
    }

    #[tokio::test]
    async fn a_card_a_migration_cleared_tells_its_holder_once() {
        let fx = Fixture::new();
        fx.db()
            .conn()
            .execute(
                "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts, cleared_ts, cleared_by, outcome)
                 VALUES (?1, 'a', 'wait', 'probe:session-turn-started', 'p', 'Ann', ?2, ?2, 'migration', 'the session-turn-started wait was removed: a message wakes you, so end your turn')",
                params![KEY, T0],
            )
            .unwrap();
        let ops = FakeOps::default();
        round(&fx, &ops, &mut Memory::default(), T0 + 1.0).await;
        let to_ann: Vec<_> = fx
            .sent()
            .into_iter()
            .filter(|(to, _)| to == "Ann")
            .collect();
        assert_eq!(to_ann.len(), 1, "{to_ann:?}");
        assert!(to_ann[0].1.contains("ended: removed"), "{to_ann:?}");
        assert!(
            to_ann[0]
                .1
                .contains("session-turn-started wait was removed"),
            "{to_ann:?}"
        );
        // Woken now: the next pass tells it no second time.
        round(&fx, &ops, &mut Memory::default(), T0 + 2.0).await;
        assert_eq!(
            fx.sent().iter().filter(|(to, _)| to == "Ann").count(),
            1,
            "told once"
        );
    }

    #[tokio::test]
    async fn a_parked_card_watching_a_condition_ends_when_it_holds() {
        let fx = Fixture::new();
        store_probe(&fx, "skill-published");
        let (id, _) = blockers::raise(
            &fx.db(),
            KEY,
            &NewBlocker {
                slug: "a",
                kind: BlockerKind::Parked,
                name: "probe:skill-published",
                target: None,
                prose: "Loup publishes the skill",
                detail: None,
                owner: Some("user"),
                raised_by: "Ann",
                next_ts: Some(T0),
                every_s: Some(300.0),
            },
            T0,
        )
        .unwrap();
        let ops = FakeOps::default();
        ops.probes
            .lock()
            .unwrap()
            .push_back(ProbeRun::Held("1.3 is out".into()));
        round(&fx, &ops, &mut Memory::default(), T0 + 1.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("held"));
        assert_eq!(fx.sent().len(), 1);
    }

    #[tokio::test]
    async fn a_card_on_a_pending_condition_waits_for_the_review_then_runs_once_accepted() {
        let fx = Fixture::new();
        propose_probe(&fx, "skill-published");
        let id = probe_card(&fx, "skill-published");
        fx.db()
            .conn()
            .execute("UPDATE blockers SET next_ts=NULL WHERE id=?1", params![id])
            .unwrap();
        let ops = FakeOps::default();
        ops.probes
            .lock()
            .unwrap()
            .push_back(ProbeRun::Held("out".into()));
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        assert_eq!(
            ops.probes.lock().unwrap().len(),
            1,
            "a pending script never runs"
        );
        assert_eq!(row(&fx, id).next_ts, None);
        let asked = |fx: &Fixture| {
            fx.sent()
                .into_iter()
                .filter(|(_, text)| text.contains("condition skill-published proposed by"))
                .count()
        };
        assert_eq!(
            asked(&fx),
            1,
            "the main session is asked once: {:?}",
            fx.sent()
        );
        round(&fx, &ops, &mut memory, T0 + 2.0).await;
        assert_eq!(asked(&fx), 1, "and not again on a later round");
        assert!(
            blockers::review_probe(
                &fx.db(),
                KEY,
                "skill-published",
                true,
                None,
                "Rex",
                T0 + 3.0
            )
            .unwrap()
        );
        round(&fx, &ops, &mut memory, T0 + 4.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("held"));
    }

    #[tokio::test]
    async fn a_lens_script_is_asked_with_the_lens_checklist_and_again_once_changed() {
        let fx = Fixture::new();
        let put = |script: &str, now: f64| {
            let new = blockers::NewProbe {
                name: "lens:deploys",
                title: "Deploys",
                description: "the deploys of the day",
                script,
                params: &[],
            };
            assert!(blockers::put_lens_probe(&fx.db(), KEY, &new, "Ann", now).unwrap());
        };
        let asked = |fx: &Fixture| {
            fx.sent()
                .into_iter()
                .filter(|(_, text)| text.contains("lens script lens:deploys set by Ann"))
                .collect::<Vec<_>>()
        };
        put("print('<p>1</p>')", T0);
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 1.0).await;
        round(&fx, &ops, &mut memory, T0 + 2.0).await;
        let sent = asked(&fx);
        assert_eq!(sent.len(), 1, "asked once: {:?}", fx.sent());
        assert!(
            sent[0].1.contains("its stdout is the lens's HTML"),
            "{sent:?}"
        );
        assert!(sent[0].1.contains("`name` `lens:deploys`"), "{sent:?}");
        put("print('<p>2</p>')", T0 + 3.0);
        round(&fx, &ops, &mut memory, T0 + 4.0).await;
        assert_eq!(asked(&fx).len(), 2, "a changed script is asked again");
    }

    #[tokio::test]
    async fn a_rejected_condition_ends_its_cards_and_the_holder_is_told_the_reasons() {
        let fx = Fixture::new();
        propose_probe(&fx, "skill-published");
        let id = probe_card(&fx, "skill-published");
        fx.db()
            .conn()
            .execute("UPDATE blockers SET next_ts=NULL WHERE id=?1", params![id])
            .unwrap();
        assert!(
            blockers::review_probe(
                &fx.db(),
                KEY,
                "skill-published",
                false,
                Some("it writes a file"),
                "Rex",
                T0 + 3.0
            )
            .unwrap()
        );
        let ops = FakeOps::default();
        round(&fx, &ops, &mut Memory::default(), T0 + 4.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("rejected"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].1.contains("it writes a file"), "{sent:?}");
    }

    fn close_ticket(fx: &Fixture, slug: &str) {
        fx.db()
            .conn()
            .execute(
                "UPDATE subjects SET closed_ts=?1 WHERE workspace=?2 AND slug=?3",
                params![T0 + 5.0, KEY, slug],
            )
            .unwrap();
    }

    #[tokio::test]
    async fn a_panel_task_link_clear_wakes_the_holder_even_when_the_target_is_still_open() {
        use crate::idleness::records::{Clearer, clear_entry};

        let fx = Fixture::new();
        let dep =
            task_deps::declare(&fx.db(), KEY, "a", "b", "b ships the API", "Ann", T0).unwrap();
        clear_entry(
            &fx.db(),
            KEY,
            dep.card_id,
            Clearer::User,
            "user",
            "cleared",
            T0,
        )
        .unwrap();
        let mut pass = BlockersPass::with_ops(Arc::new(FakeOps::default()));
        pass.run(&fx.swarm).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while fx.sent().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the panel clear must wake the ticket holder on the blockers pass");
        assert_eq!(fx.sent()[0].0, "Ann");
        assert!(
            fx.sent()[0]
                .1
                .starts_with(&format!("[a] B{} cleared by the user", dep.card_id))
        );
        assert!(tickets::get(&fx.db(), KEY, "b").unwrap().closed.is_none());
    }

    #[tokio::test]
    async fn a_link_resolves_done_when_its_target_closes_merged_or_with_no_pull_request() {
        let fx = Fixture::new();
        task_deps::declare(&fx.db(), KEY, "a", "b", "b ships the API", "Ann", T0).unwrap();
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert_eq!(task_deps::open_of(&fx.db(), KEY, "a").unwrap().len(), 1);
        close_ticket(&fx, "b");
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        round(&fx, &ops, &mut memory, T0 + 30.0).await;
        assert!(task_deps::open_of(&fx.db(), KEY, "a").unwrap().is_empty());
        assert!(blockers::open_of(&fx.db(), KEY, "a").unwrap().is_empty());
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "Ann");
        assert!(sent[0].1.starts_with("[a] Waits on b ended: done"));
        let by: Option<String> = fx
            .db()
            .conn()
            .query_row(
                "SELECT resolved_by FROM task_deps WHERE workspace=?1 AND slug='a'",
                params![KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(by.as_deref(), Some("done:b"));
    }

    #[tokio::test]
    async fn a_link_to_a_target_closed_without_merging_resolves_unmerged_and_opens_a_broken_agent_card()
     {
        let fx = Fixture::new();
        fx.db()
            .conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'b', 'o/r', 3, 'closed', 'branch', 0)",
                params![KEY],
            )
            .unwrap();
        task_deps::declare(&fx.db(), KEY, "a", "b", "b ships the API", "Ann", T0).unwrap();
        close_ticket(&fx, "b");
        let (ops, mut memory) = (FakeOps::default(), Memory::default());
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        let cards = blockers::open_of(&fx.db(), KEY, "a").unwrap();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert_eq!(cards[0].kind, BlockerKind::BrokenAgent);
        assert_eq!(cards[0].name, "dep-unmerged");
        let sent = fx.sent();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].1.contains("b closed without merging"));
        let by: Option<String> = fx
            .db()
            .conn()
            .query_row(
                "SELECT resolved_by FROM task_deps WHERE workspace=?1 AND slug='a'",
                params![KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(by.as_deref(), Some("unmerged:b"));
    }

    #[tokio::test]
    async fn a_ticket_closed_watch_ends_on_plain_closure_even_with_an_unmerged_pr() {
        let fx = Fixture::new();
        fx.db()
            .conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'b', 'o/r', 3, 'closed', 'branch', 0)",
                params![KEY],
            )
            .unwrap();
        let id = card(&fx, "a", "probe:ticket-closed", Some(r#"{"ticket":"b"}"#));
        blockers::set_next(&fx.db(), KEY, id, Some(T0 + 1.0)).unwrap();
        close_ticket(&fx, "b");
        let ops = FakeOps::default();
        ops.probes
            .lock()
            .unwrap()
            .push_back(ProbeRun::Held("ticket b closed".to_owned()));
        round(&fx, &ops, &mut Memory::default(), T0 + 10.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("held"));
        assert!(blockers::open_of(&fx.db(), KEY, "a").unwrap().is_empty());
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].1.contains("ticket b closed"), "{sent:?}");
    }

    #[tokio::test]
    async fn a_closed_ticket_has_its_cards_cleared_and_nobody_is_woken() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "node-online", Some("laptop"));
        let broken = crate::idleness::records::open_broken(
            &fx.db(),
            KEY,
            "a",
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "Stopped.",
            None,
            T0,
        )
        .unwrap();
        close_ticket(&fx, "a");
        let ops = FakeOps::default();
        *ops.online.lock().unwrap() = true;
        round(&fx, &ops, &mut Memory::default(), T0 + 10.0).await;
        for id in [id, broken] {
            let r = row(&fx, id);
            assert_eq!(r.outcome.as_deref(), Some("ticket-closed"));
            assert_eq!(r.cleared_by.as_deref(), Some("overlord"));
        }
        assert!(fx.sent().is_empty());
    }

    fn rule_card(fx: &Fixture, slug: &str, raised_by: &str) -> i64 {
        blockers::raise(
            &fx.db(),
            KEY,
            &NewBlocker {
                slug,
                kind: BlockerKind::Rule,
                name: "opaque-script",
                target: Some(raised_by),
                prose: "Refused by rule opaque-script",
                detail: None,
                owner: None,
                raised_by,
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap()
        .0
    }

    fn retire(fx: &Fixture, name: &str) {
        fx.db()
            .conn()
            .execute(
                "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name=?",
                params![T0, KEY, name],
            )
            .unwrap();
    }

    #[tokio::test]
    async fn a_retired_sessions_cards_end_and_a_live_ones_stay() {
        let fx = Fixture::new();
        let held_by_ann = card(&fx, "a", "node-online", Some("laptop"));
        let ann_rule_on_b = rule_card(&fx, "b", "Ann");
        let bob_rule = rule_card(&fx, "b", "Bob");
        retire(&fx, "Ann");
        round(&fx, &FakeOps::default(), &mut Memory::default(), T0 + 10.0).await;
        for id in [held_by_ann, ann_rule_on_b] {
            let r = row(&fx, id);
            assert_eq!(r.outcome.as_deref(), Some("session-retired"), "{r:?}");
            assert_eq!(r.cleared_by.as_deref(), Some("overlord"));
        }
        assert!(row(&fx, bob_rule).cleared_ts.is_none());
        assert!(fx.sent().is_empty());
    }

    #[tokio::test]
    async fn a_node_card_ends_when_its_node_is_online() {
        let fx = Fixture::new();
        let id = card(&fx, "a", "node-online", Some("laptop"));
        let ops = FakeOps::default();
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        assert!(row(&fx, id).cleared_ts.is_none());
        *ops.online.lock().unwrap() = true;
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("online"));
        assert_eq!(fx.sent().len(), 1);
    }

    fn live(subagents: &[&str], background: bool) -> LocalJobs {
        LocalJobs::Live {
            pid: Some(4242),
            subagents: subagents
                .iter()
                .map(|id| local_jobs::Subagent {
                    id: (*id).to_owned(),
                    agent: "task".to_owned(),
                    description: Some(format!("work of {id}")),
                    status: "running".to_owned(),
                    started: Some(T0),
                })
                .collect(),
            background,
        }
    }

    /// Ann's agent runs as the pane `Ann`, and her ticket `a` waits on her own jobs (raised on pid 4242).
    fn local_jobs_card(fx: &Fixture) -> i64 {
        fx.db()
            .conn()
            .execute(
                "UPDATE sessions SET pane='Ann' WHERE workspace=?1 AND name='Ann'",
                params![KEY],
            )
            .unwrap();
        card(fx, "a", "local-jobs-done", Some("4242"))
    }

    fn open_broken_named(fx: &Fixture, cause: &str) -> Vec<BlockerRow> {
        blockers::open_of(&fx.db(), KEY, "a")
            .unwrap()
            .into_iter()
            .filter(|c| c.kind == BlockerKind::BrokenAgent && c.name == cause)
            .collect()
    }

    #[tokio::test]
    async fn a_local_jobs_card_names_what_runs_and_ends_settled_once_all_settle() {
        let fx = Fixture::new();
        let id = local_jobs_card(&fx);
        let ops = FakeOps::default();
        *ops.jobs.lock().unwrap() = Some(live(&["0-Scout", "1-Fix"], true));
        let mut memory = Memory::default();
        round(&fx, &ops, &mut memory, T0 + 10.0).await;
        let held = row(&fx, id);
        assert!(held.cleared_ts.is_none());
        assert_eq!(
            held.prose,
            "Waits for its 2 sub-agents and background jobs to settle"
        );
        let detail = held.detail.unwrap();
        assert!(
            detail.contains("sub-agent 0-Scout (task, running"),
            "{detail}"
        );
        assert!(detail.contains("background jobs pending"), "{detail}");
        *ops.jobs.lock().unwrap() = Some(live(&["1-Fix"], false));
        round(&fx, &ops, &mut memory, T0 + 20.0).await;
        assert!(row(&fx, id).cleared_ts.is_none());
        assert!(fx.sent().is_empty());
        *ops.jobs.lock().unwrap() = Some(live(&[], false));
        round(&fx, &ops, &mut memory, T0 + 30.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("settled"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0]
                .1
                .starts_with(&format!("[a] B{id} wait-local-jobs-done ended: settled")),
            "{sent:?}"
        );
    }

    #[tokio::test]
    async fn an_unreadable_agent_holds_the_card() {
        let fx = Fixture::new();
        let id = local_jobs_card(&fx);
        let ops = FakeOps::default();
        round(&fx, &ops, &mut Memory::default(), T0 + 10.0).await;
        assert!(row(&fx, id).cleared_ts.is_none());
    }

    #[tokio::test]
    async fn jobs_whose_child_died_or_relaunched_end_died_with_an_alert_naming_them() {
        for after in [LocalJobs::Gone, {
            let LocalJobs::Live {
                subagents,
                background,
                ..
            } = live(&[], false)
            else {
                unreachable!()
            };
            LocalJobs::Live {
                pid: Some(9999),
                subagents,
                background,
            }
        }] {
            let fx = Fixture::new();
            let id = local_jobs_card(&fx);
            let ops = FakeOps::default();
            let mut memory = Memory::default();
            *ops.jobs.lock().unwrap() = Some(live(&["0-Scout"], false));
            round(&fx, &ops, &mut memory, T0 + 10.0).await;
            *ops.jobs.lock().unwrap() = Some(after.clone());
            round(&fx, &ops, &mut memory, T0 + 20.0).await;
            assert_eq!(row(&fx, id).outcome.as_deref(), Some("died"), "{after:?}");
            let alert = open_broken_named(&fx, local_jobs::CAUSE_DIED);
            assert_eq!(alert.len(), 1, "{after:?}");
            assert!(alert[0].detail.as_deref().unwrap_or("").contains("0-Scout"));
            let sent = fx.sent();
            assert_eq!(sent.len(), 1);
            assert!(sent[0].1.contains("ended: died"), "{sent:?}");
            assert!(sent[0].1.contains("0-Scout"), "{sent:?}");
            // The holder records its stop again: the alert ends.
            card(&fx, "a", "node-online", Some("laptop"));
            round(&fx, &ops, &mut memory, T0 + 30.0).await;
            assert!(open_broken_named(&fx, local_jobs::CAUSE_DIED).is_empty());
        }
    }

    #[tokio::test]
    async fn a_wait_past_its_bound_opens_one_alert_naming_the_jobs_that_ends_with_the_wait() {
        let fx = Fixture::new();
        let id = local_jobs_card(&fx);
        let ops = FakeOps::default();
        let mut memory = Memory::default();
        *ops.jobs.lock().unwrap() = Some(live(&["0-Scout"], true));
        let bound = 120.0 * 60.0;
        round(&fx, &ops, &mut memory, T0 + bound - 60.0).await;
        assert!(open_broken_named(&fx, local_jobs::CAUSE_OVERRAN).is_empty());
        round(&fx, &ops, &mut memory, T0 + bound + 60.0).await;
        round(&fx, &ops, &mut memory, T0 + bound + 120.0).await;
        let alert = open_broken_named(&fx, local_jobs::CAUSE_OVERRAN);
        assert_eq!(alert.len(), 1);
        assert!(
            alert[0].prose.contains("1 sub-agent and background jobs"),
            "{}",
            alert[0].prose
        );
        assert!(alert[0].detail.as_deref().unwrap_or("").contains("0-Scout"));
        let sent = fx.sent();
        assert_eq!(sent.len(), 1, "the holder is told once: {sent:?}");
        assert!(sent[0].1.contains("past its bound"), "{sent:?}");
        *ops.jobs.lock().unwrap() = Some(live(&[], false));
        round(&fx, &ops, &mut memory, T0 + bound + 180.0).await;
        assert_eq!(row(&fx, id).outcome.as_deref(), Some("settled"));
        assert!(open_broken_named(&fx, local_jobs::CAUSE_OVERRAN).is_empty());
    }

    #[test]
    fn a_session_waiting_on_its_own_jobs_is_declared_and_read_as_waiting() {
        let fx = Fixture::new();
        local_jobs_card(&fx);
        let db = fx.db();
        assert!(covered(&db, KEY, "a", Some("Ann"), T0).unwrap().declared());
        assert!(local_jobs::waits_on_local_jobs(&db, KEY, "Ann").unwrap());
        assert!(!local_jobs::waits_on_local_jobs(&db, KEY, "Bob").unwrap());
    }
}
