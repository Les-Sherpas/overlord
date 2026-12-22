//! The boot loop's `ci_main` pass: one read of main's history and its Actions checks a round, and what main's head
//! calls for. A red head has its run restarted once; a head green on the restart is noted flaky and opens nothing; a
//! head still red after the restart opens a fix ticket with the failing checks, a log excerpt, the merges since the
//! last green run and the flaky commits. While an earlier fix ticket is open, the next failure is told to its session
//! instead of a second ticket. When no ticket can be dispatched, the main session is told. A head that spends its
//! stale-after window (`ci-main.stale-after-seconds`) without a check is told to the main session once
//! ([`head_is_stale`]). Each commit is acted on once
//! ([`State`]). A red head acted on, and a failed release job, also tell the orchestrator `[merge] CI red …`
//! ([`crate::merge::ci_red`]) when the watched repository has a live merge slot: a red base holds its calls.

use std::path::Path;
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::CiCheck;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::actions::{self, AttemptJobs};
use super::body::{EXCERPT_LINES, FailedJob, Failure, MAX_JOBS, Since, body, slug, title};
use super::decide::{Decision, decide, head_is_stale};
use super::github::{
    Check, Commit, RELEASE_WORKFLOW, Run, Verdict, main_history, release_exists, release_tag,
};
use super::state::{Acted, Restarted, State};
use crate::daemon::boot::Pass;
use crate::merge::attach::repo_auth;
use crate::merge::ci_red::{CiRed, RedOn};
use crate::merge::slots::{live_slots, tell_orchestrator_on};
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::rpc::backend::BoxFuture;
use crate::store::stored::{stored_int, stored_text};
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch};

/// `ci-main.repo`: the repository (`owner/name`) whose main is watched, in the workspace that stores it; empty: no
/// watch.
pub const REPO_SETTING: &str = "ci-main.repo";
pub const BRANCH: &str = "main";
/// Flaky commits listed in a ticket.
const MAX_FLAKY: usize = 5;
/// Slug prefix of every fix ticket: an open one is where a later failure is told.
pub const SLUG_PREFIX: &str = "ci-main-";

/// What the pass watches and where it dispatches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiConfig {
    pub workspace: String,
    /// The repository (`owner/name`) whose main's checks are read.
    pub repo: String,
    /// `ci-main.stale-after-seconds`: how long a commit on main may have no check at all before it counts as having
    /// no run at all.
    pub stale_after_secs: i64,
}

impl CiConfig {
    /// What workspace `key` watches (`ci-main.repo`); `None` while it is empty.
    pub fn of_workspace(db: &Db, key: &str) -> Result<Option<CiConfig>, Error> {
        let repo = stored_text(db, key, REPO_SETTING, "")?;
        let repo = repo.trim();
        if repo.is_empty() {
            return Ok(None);
        }
        Ok(Some(CiConfig {
            workspace: key.to_owned(),
            repo: repo.to_owned(),
            stale_after_secs: stored_int(
                db,
                key,
                crate::config::stored::CI_STALE_AFTER_SETTING,
                crate::config::stored::CI_STALE_AFTER_SECONDS,
            )?,
        }))
    }
}

/// Refuses a `ci-main.repo` that is not `owner/name`.
pub fn check_repo(text: &str) -> Result<(), Error> {
    let ok = text.split_once('/').is_some_and(|(owner, name)| {
        [owner, name]
            .iter()
            .all(|part| !part.is_empty() && !part.contains(|c: char| c.is_whitespace() || c == '/'))
    });
    if ok {
        return Ok(());
    }
    Err(Error::refused(format!(
        "{REPO_SETTING} takes a repository as owner/name (acme/app), not {}",
        overlord_core::json::repr(text)
    )))
}

/// A fix ticket to dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiTicket {
    pub slug: String,
    pub title: String,
    pub body: String,
    /// The watched repository (`owner/name`, `ci-main.repo`): the clone the ticket works in, so a workspace that names
    /// no repository of its own still starts it.
    pub repo: String,
}

/// What the pass asks of the swarm: a ticket dispatched onto a fresh session. The real one is [`SwarmHost`].
pub trait CiHost: Send + Sync + std::fmt::Debug {
    fn dispatch<'a>(&'a self, key: &'a str, ticket: &'a CiTicket) -> BoxFuture<'a, ()>;
}

/// What one pass reads and acts through.
#[derive(Clone, Copy)]
pub struct CiDeps<'a> {
    pub db: &'a Mutex<Db>,
    pub notify: &'a dyn Notify,
    pub host: &'a dyn CiHost,
    pub exec: &'a dyn Exec,
    /// `GH_TOKEN` of the repository's account, empty for the host's.
    pub gh_env: &'a [(String, String)],
    pub config: &'a CiConfig,
    pub state_file: &'a Path,
    /// Epoch seconds now: how old main's head is when no check reported on it.
    pub now: f64,
}

// By hand: `gh_env` holds the account's token.
impl std::fmt::Debug for CiDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiDeps")
            .field("config", &self.config)
            .field("state_file", &self.state_file)
            .finish_non_exhaustive()
    }
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CiOutcome {
    Idle,
    Green,
    /// The head was green on the run `id`'s restart of its red one.
    Flaky(u64),
    /// The red run `id` was restarted.
    Restarted(u64),
    Ticket(String),
    /// The head failed while ticket `slug` was open: its session was told.
    Appended(String),
    /// No ticket could be dispatched: the main session was told.
    MainTold,
    /// Main's head `sha` has had no check for the workspace's stale-after window: the main session was told.
    Stale(String),
    /// Main's head failed only in the release workflow, and the release `tag` it cuts already exists: no ticket.
    ReleaseCut(String),
}

fn lock(db: &Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An open fix ticket: where a later failure is told.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenTicket {
    slug: String,
    session: Option<String>,
}

fn open_ticket(db: &Db, workspace: &str) -> Result<Option<OpenTicket>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT slug, session FROM subjects WHERE workspace=? AND slug LIKE ? AND closed_ts IS NULL
             ORDER BY created_ts DESC LIMIT 1",
            [workspace, &format!("{SLUG_PREFIX}%")],
            |r| {
                Ok(OpenTicket {
                    slug: r.get(0)?,
                    session: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// What the ticket says about the red head `failed` (`history`'s first commit): its failing checks with their log
/// ends, the merges since the newest older green commit in `history`, and the commits `state` noted flaky.
async fn collect(
    deps: &CiDeps<'_>,
    history: &[Commit],
    failed: &Run,
    state: &State<'_>,
    attempt: Option<&AttemptJobs>,
) -> Failure {
    let mut jobs = Vec::new();
    for check in failed.red_checks().take(MAX_JOBS) {
        let (step, log) = match attempt {
            Some(attempt) => {
                attempt
                    .log(
                        deps.exec,
                        deps.gh_env,
                        &deps.config.repo,
                        check,
                        EXCERPT_LINES,
                    )
                    .await
            }
            None => {
                actions::failed_job_log(
                    deps.exec,
                    deps.gh_env,
                    &deps.config.repo,
                    0,
                    &check.name,
                    EXCERPT_LINES,
                )
                .await
            }
        };
        jobs.push(FailedJob {
            name: check.name.clone(),
            url: check.url.clone(),
            step,
            excerpt: log,
        });
    }
    let green = history.iter().enumerate().skip(1).find_map(|(at, commit)| {
        Run::of(commit, &deps.config.repo)
            .filter(|run| run.verdict == Verdict::Green)
            .map(|run| (at, run))
    });
    let since = match green {
        None => Since::NoGreen,
        Some((at, run)) => Since::Green {
            run,
            merged: history.iter().take(at).rev().cloned().collect(),
        },
    };
    Failure {
        run: failed.clone(),
        restarted: attempt.is_some(),
        jobs,
        since,
        flaky: state.flaky(MAX_FLAKY),
    }
}

/// A red head, after its restart or when its check links no run to restart: a ticket, or the open ticket's session
/// told, or the main session told that no ticket could start. Noted in `state` only once one of the three was done,
/// so a failure nobody heard of is tried again.
async fn act_on_failure(
    deps: &CiDeps<'_>,
    history: &[Commit],
    failed: &Run,
    state: &mut State<'_>,
    attempt: Option<&AttemptJobs>,
) -> Result<CiOutcome, Error> {
    let key = deps.config.workspace.as_str();
    let run_id = failed.run_id;
    let failure = collect(deps, history, failed, state, attempt).await;
    let open = open_ticket(&lock(deps.db), key)?;
    if let Some(open) = open {
        let text = format!(
            "Main failed again at {} while this ticket is open: {}\n\n{}",
            crate::sha::short(&failed.sha),
            failed.url,
            body(&failure)
        );
        let why = if let Some(session) = &open.session {
            let notice = Notice {
                tag: &open.slug,
                subject: "main is red again",
                from: OVERLORD,
                body: &text,
            };
            match tell(deps.notify, session, &notice).await {
                Ok(()) => {
                    state.set_acted(
                        &failed.sha,
                        run_id,
                        Acted::Appended {
                            slug: open.slug.clone(),
                        },
                    );
                    return Ok(CiOutcome::Appended(open.slug));
                }
                Err(e) => format!("its holder `{session}` could not be told: {}", e.message()),
            }
        } else {
            "it has no session holder".to_owned()
        };
        let text = format!(
            "The fix ticket `{}` is still open, but {why}. No second ticket was opened.\n\n{text}",
            open.slug
        );
        let notice = Notice {
            tag: "ci-main",
            subject: "main is red; the open fix ticket's holder was not told",
            from: OVERLORD,
            body: &text,
        };
        tell_main(deps.notify, deps.db, key, &notice).await?;
        state.set_acted(&failed.sha, run_id, Acted::MainTold { why });
        return Ok(CiOutcome::MainTold);
    }
    let ticket = CiTicket {
        slug: slug(failed),
        title: title(&failure),
        body: body(&failure),
        repo: deps.config.repo.clone(),
    };
    let why = match deps.host.dispatch(key, &ticket).await {
        Ok(()) => {
            state.set_acted(
                &failed.sha,
                run_id,
                Acted::Ticket {
                    slug: ticket.slug.clone(),
                },
            );
            return Ok(CiOutcome::Ticket(ticket.slug));
        }
        Err(e) => e.message().to_owned(),
    };
    tracing::info!(
        "overlordd: ci-main: ticket {} not dispatched: {why}",
        ticket.slug
    );
    let text = format!(
        "Main is red ({}) and its fix ticket `{}` could not be dispatched: {why}\n\n{}",
        failed.url, ticket.slug, ticket.body
    );
    let notice = Notice {
        tag: "ci-main",
        subject: "main is red; no fix ticket could start",
        from: OVERLORD,
        body: &text,
    };
    tell_main(deps.notify, deps.db, key, &notice).await?;
    state.set_acted(&failed.sha, run_id, Acted::MainTold { why });
    Ok(CiOutcome::MainTold)
}

/// [`act_on_failure`], then the orchestrator told of each red check of `failed` ([`tell_orchestrator_red`]).
async fn act_and_tell(
    deps: &CiDeps<'_>,
    history: &[Commit],
    failed: &Run,
    state: &mut State<'_>,
    attempt: Option<&AttemptJobs>,
) -> Result<CiOutcome, Error> {
    let outcome = act_on_failure(deps, history, failed, state, attempt).await?;
    state.save(deps.state_file)?;
    let what = match &outcome {
        CiOutcome::Ticket(slug) => format!("overlord opened the fix ticket `{slug}`"),
        CiOutcome::Appended(slug) => format!("overlord told its open fix ticket `{slug}`"),
        CiOutcome::MainTold => "the failure was reported to the main session".to_owned(),
        CiOutcome::Idle
        | CiOutcome::Green
        | CiOutcome::Flaky(_)
        | CiOutcome::Restarted(_)
        | CiOutcome::Stale(_)
        | CiOutcome::ReleaseCut(_) => return Ok(outcome),
    };
    let repo = &deps.config.repo;
    let prose = format!(
        "{repo}#{BRANCH}'s CI is red on {} ({}): {what}. A red base holds its calls: call nothing on \
         {repo}#{BRANCH} but the fix's own slot until a later run on it is green. This is said once for this commit.",
        crate::sha::short(&failed.sha),
        failed.url
    );
    let checks: Vec<&Check> = failed.red_checks().collect();
    tell_orchestrator_red(
        deps,
        &RedOn::Push {
            branch: BRANCH.to_owned(),
        },
        &failed.sha,
        &checks,
        &prose,
    )
    .await;
    Ok(outcome)
}

/// Tell the orchestrator `[merge] CI red …` of each of `checks`, red on `sha`, when the watched repository has a live
/// merge slot in the workspace. Best effort: a failure is logged.
async fn tell_orchestrator_red(
    deps: &CiDeps<'_>,
    on: &RedOn,
    sha: &str,
    checks: &[&Check],
    prose: &str,
) {
    let key = deps.config.workspace.as_str();
    let repo = deps.config.repo.as_str();
    let has_slot = match live_slots(&lock(deps.db), key) {
        Ok(slots) => slots.iter().any(|s| s.repo.eq_ignore_ascii_case(repo)),
        Err(e) => {
            tracing::info!("overlordd: ci-main: live slots: {}", e.message());
            return;
        }
    };
    if !has_slot {
        return;
    }
    for check in checks {
        let check = CiCheck {
            name: check.name.clone(),
            url: check.url.clone(),
        };
        let red = CiRed::new(on.clone(), repo, sha, &check);
        let told = tell_orchestrator_on(
            deps.db,
            deps.notify,
            key,
            &red.subject(),
            None,
            &red.body(prose),
        )
        .await;
        if let Err(e) = told {
            tracing::warn!(
                "overlordd: ci-main: CI red {} on {sha}: nobody told: {}",
                check.name,
                e.message()
            );
        }
    }
}

/// A release job (`release / macos`, `release / deb`, `release / apt`, `release / tap`) that failed on one of main's
/// commits is told to the main session once: it runs on the commit the release was merged or tagged on, never on
/// main's newer head, and nothing else watches it.
async fn tell_failed_release_jobs(
    deps: &CiDeps<'_>,
    history: &[Commit],
    state: &mut State<'_>,
) -> Result<(), Error> {
    for commit in history {
        let failed: Vec<_> = commit.failed_release_checks().collect();
        if failed.is_empty() || state.tag_failure_told(&commit.sha) {
            continue;
        }
        let list = failed
            .iter()
            .map(|c| format!("- {}: {}", c.name, c.url))
            .collect::<Vec<_>>()
            .join("\n");
        let text = format!(
            "A release job failed on {} ({}), the commit a release was merged or tagged on:\n{list}\n\
             Its release is missing what that job builds or ships. Read the failed job's log on {}; once the \
             cause is fixed, run the `release` workflow by hand (`workflow_dispatch`) with `tag=vX.Y.Z` to rebuild \
             it. This is said once for this commit.",
            crate::sha::short(&commit.sha),
            crate::watch429::ticket::plain(&commit.subject),
            deps.config.repo,
        );
        let notice = Notice {
            tag: "ci-main",
            subject: "a release pipeline failed",
            from: OVERLORD,
            body: &text,
        };
        if let Err(e) = tell_main(deps.notify, deps.db, &deps.config.workspace, &notice).await {
            tracing::warn!(
                "overlordd: ci-main: release failure on {} not delivered: {}",
                commit.sha,
                e.message(),
            );
            continue;
        }
        state.set_tag_failure_told(&commit.sha);
        state.save(deps.state_file)?;
        let prose = format!(
            "A release job of {} failed on {}: overlord told the main session to arrange a rebuild. It holds no \
             call. This is said once for this commit.",
            deps.config.repo,
            crate::sha::short(&commit.sha),
        );
        tell_orchestrator_red(deps, &RedOn::Tag, &commit.sha, &failed, &prose).await;
    }
    Ok(())
}

/// The release tag main's red `head` cut, when its only red check is [`RELEASE_WORKFLOW`] on a release commit and
/// that GitHub Release already exists: the release was cut before the workflow ran (by hand, while Actions was
/// down), so the release step's duplicate-tag failure is no defect of main.
async fn already_cut_release(
    deps: &CiDeps<'_>,
    head: &Commit,
    run: &Run,
    state: &mut State<'_>,
) -> Result<Option<CiOutcome>, Error> {
    if run.verdict != Verdict::Red || !run.red_checks().all(|c| c.name == RELEASE_WORKFLOW) {
        return Ok(None);
    }
    let Some(tag) = release_tag(&head.subject) else {
        return Ok(None);
    };
    if !release_exists(deps.exec, deps.gh_env, &deps.config.repo, &tag).await? {
        return Ok(None);
    }
    tracing::info!(
        "overlordd: ci-main: {} failed only in {RELEASE_WORKFLOW} ({}) and release {tag} exists: no ticket",
        crate::sha::short(&run.sha),
        run.url
    );
    state.set_acted(&run.sha, run.run_id, Acted::ReleaseCut { tag: tag.clone() });
    state.save(deps.state_file)?;
    Ok(Some(CiOutcome::ReleaseCut(tag)))
}

/// Reserve a rerun only when the red rollup matches the current completed attempt. Persist the reservation
/// first: a broken connection or interrupted process does not prove that GitHub rejected the request.
async fn restart_once(
    deps: &CiDeps<'_>,
    state: &mut State<'_>,
    run: Run,
) -> Result<CiOutcome, Error> {
    let repo = deps.config.repo.as_str();
    let Some(current) =
        actions::completed_attempt(deps.exec, deps.gh_env, repo, &run.sha, run.run_id)
            .await?
            .filter(|current| current.failed)
    else {
        return Ok(CiOutcome::Idle);
    };
    let Some(jobs) =
        actions::attempt_jobs(deps.exec, deps.gh_env, repo, &run.sha, current.attempt).await?
    else {
        return Ok(CiOutcome::Idle);
    };
    let mut baseline_jobs = Vec::new();
    let mut failed = Vec::new();
    for check in run
        .red_checks()
        .filter(|check| check.run.run_id == run.run_id)
    {
        let Some(id) = jobs.baseline_job_id(repo, check) else {
            return Ok(CiOutcome::Idle);
        };
        baseline_jobs.push(id);
        failed.push(check.name.clone());
    }
    state.set_restarted(
        &run.sha,
        Restarted {
            run_id: run.run_id,
            attempt: current.attempt.attempt,
            url: run.url,
            failed,
            baseline_jobs,
        },
    );
    state.save(deps.state_file)?;
    match actions::restart(deps.exec, deps.gh_env, repo, run.run_id).await {
        actions::RestartSubmission::Accepted => Ok(CiOutcome::Restarted(run.run_id)),
        actions::RestartSubmission::Rejected(error) => {
            if state.clear_rejected_restart(&run.sha, run.run_id, current.attempt.attempt) {
                state.save(deps.state_file)?;
            }
            Err(error)
        }
        actions::RestartSubmission::Uncertain(error) => Err(error),
    }
}

struct VerifiedRerun {
    history: Vec<Commit>,
    head: Run,
    run: Run,
    jobs: AttemptJobs,
}

/// The restart and main's full gate are different observations. Only current jobs of the reserved run
/// can prove its result; a fresh rollup confirms those jobs still answer for main's current head.
async fn verify_rerun(
    deps: &CiDeps<'_>,
    sha: &str,
    restart: &Restarted,
) -> Result<Option<VerifiedRerun>, Error> {
    let repo = deps.config.repo.as_str();
    let Some(current) =
        actions::completed_attempt(deps.exec, deps.gh_env, repo, sha, restart.run_id)
            .await?
            .filter(|current| current.attempt.attempt > restart.attempt)
    else {
        return Ok(None);
    };
    let Some(jobs) =
        actions::attempt_jobs(deps.exec, deps.gh_env, repo, sha, current.attempt).await?
    else {
        return Ok(None);
    };
    let history = main_history(deps.exec, deps.gh_env, repo, BRANCH).await?;
    let Some(commit) = history.first().filter(|commit| commit.sha == sha) else {
        return Ok(None);
    };
    let Some(head) = Run::of(commit, repo).filter(|run| run.verdict != Verdict::Running) else {
        return Ok(None);
    };
    let checks: Vec<_> = head
        .checks
        .iter()
        .filter(|check| {
            jobs.job_id(repo, check)
                .is_some_and(|id| !restart.baseline_jobs.contains(&id))
        })
        .cloned()
        .collect();
    if !restart
        .failed
        .iter()
        .all(|name| checks.iter().any(|check| &check.name == name))
    {
        return Ok(None);
    }
    let red = checks.iter().any(|check| check.state.red());
    if red && !current.failed
        || !red && current.failed && !jobs.failures_are_non_gating(repo, commit)
    {
        return Ok(None);
    }
    let verdict = if red { Verdict::Red } else { Verdict::Green };
    let run = Run {
        sha: sha.to_owned(),
        run_id: restart.run_id,
        attempt: current.attempt.attempt,
        url: restart.url.clone(),
        verdict,
        checks,
    };
    Ok(Some(VerifiedRerun {
        history,
        head,
        run,
        jobs,
    }))
}

/// One pass: read main's history, decide on its head, act, and keep what was done.
pub async fn ci_main(deps: &CiDeps<'_>) -> Result<CiOutcome, Error> {
    let repo = deps.config.repo.as_str();
    let history = main_history(deps.exec, deps.gh_env, repo, BRANCH).await?;
    let head = history.first().and_then(|c| Run::of(c, repo));
    let mut state = State::load(deps.state_file, &deps.config.workspace, repo)?;
    tell_failed_release_jobs(deps, &history, &mut state).await?;
    if let Some(commit) = history.first()
        && head_is_stale(
            commit,
            head.as_ref(),
            &state,
            deps.now,
            deps.config.stale_after_secs,
        )
    {
        let minutes = deps.config.stale_after_secs / 60;
        let text = format!(
            "Main's head {} ({}) was pushed over {minutes} minutes ago and GitHub Actions has posted no check on \
             it: no run ran for it, so nothing watches main until the next push. Look at the repository's Actions \
             runs and its workflow enablement; a run can be started again from the Actions tab. This is said once \
             for this commit.",
            crate::sha::short(&commit.sha),
            crate::watch429::ticket::plain(&commit.subject),
        );
        let notice = Notice {
            tag: "ci-main",
            subject: "main's head has no check",
            from: OVERLORD,
            body: &text,
        };
        tell_main(deps.notify, deps.db, &deps.config.workspace, &notice).await?;
        state.set_stale_told(&commit.sha);
        state.save(deps.state_file)?;
        return Ok(CiOutcome::Stale(commit.sha.clone()));
    }
    let (Some(commit), Some(head)) = (history.first(), head) else {
        return Ok(CiOutcome::Idle);
    };
    match decide(&head, &state) {
        Decision::Idle => Ok(CiOutcome::Idle),
        Decision::Green => Ok(CiOutcome::Green),
        Decision::Restart => {
            if let Some(outcome) = already_cut_release(deps, commit, &head, &mut state).await? {
                return Ok(outcome);
            }
            if head.run_id == 0 {
                act_and_tell(deps, &history, &head, &mut state, None).await
            } else {
                restart_once(deps, &mut state, head).await
            }
        }
        Decision::Reconcile(restart) => {
            let Some(verified) = verify_rerun(deps, &head.sha, restart).await? else {
                return Ok(CiOutcome::Idle);
            };
            if verified.run.verdict == Verdict::Red {
                if let Some(commit) = verified.history.first()
                    && let Some(outcome) =
                        already_cut_release(deps, commit, &verified.head, &mut state).await?
                {
                    return Ok(outcome);
                }
                return act_and_tell(
                    deps,
                    &verified.history,
                    &verified.run,
                    &mut state,
                    Some(&verified.jobs),
                )
                .await;
            }
            if verified.head.verdict != Verdict::Green {
                return Ok(CiOutcome::Idle);
            }
            let run = verified.run;
            tracing::info!(
                "overlordd: ci-main: {} was red and green on its restart ({}): flaky, no ticket",
                crate::sha::short(&run.sha),
                run.url
            );
            state.set_acted(&run.sha, run.run_id, Acted::Flaky);
            state.save(deps.state_file)?;
            Ok(CiOutcome::Flaky(run.run_id))
        }
    }
}

/// The real [`CiHost`]: the ticket dispatched onto a session spawned for it (the workspace's default model).
#[derive(Debug)]
pub struct SwarmHost<'a> {
    pub swarm: &'a Swarm,
    pub exec: Arc<dyn Exec>,
}

impl CiHost for SwarmHost<'_> {
    fn dispatch<'a>(&'a self, key: &'a str, ticket: &'a CiTicket) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            dispatch(
                self.swarm,
                self.exec.as_ref(),
                key,
                &Dispatch {
                    to: None,
                    slug: &ticket.slug,
                    title: &ticket.title,
                    body: &ticket.body,
                    repo: Some(&ticket.repo),
                    todos: &[],
                    opened_by: None,
                    follows: None,
                    project: None,
                    profile: crate::profile::Profile::Worker,
                    custom: None,
                    model: None,
                    placement: &overlord_core::placement::NO_PLACEMENT_INPUTS,
                },
            )
            .await
            .map(|_| ())
        })
    }
}

/// The boot loop's `ci_main` pass. A failure is logged, never the round's.
#[derive(Debug)]
pub struct CiMainPass {
    exec: Arc<dyn Exec>,
}

impl CiMainPass {
    pub fn new(exec: Arc<dyn Exec>) -> CiMainPass {
        CiMainPass { exec }
    }

    /// One round for the workspace `config` names.
    async fn once(&self, s: &Swarm, config: &CiConfig) -> Result<CiOutcome, Error> {
        let auth = repo_auth(
            &s.db,
            &self.exec,
            &s.github,
            &config.workspace,
            &config.repo,
        )
        .await?;
        let state_file = s.state_dir()?.path().join("ci-main.json");
        let host = SwarmHost {
            swarm: s,
            exec: Arc::clone(&self.exec),
        };
        ci_main(&CiDeps {
            db: &s.db,
            notify: s.notify.as_ref(),
            host: &host,
            exec: self.exec.as_ref(),
            gh_env: auth.env(),
            config,
            state_file: &state_file,
            now: s.now(),
        })
        .await
    }
}

impl Pass for CiMainPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let keys = match list_workspaces(&lock(&s.db)) {
                Ok(workspaces) => workspaces,
                Err(e) => {
                    tracing::info!("overlordd: ci-main: {}", e.message());
                    return Ok(());
                }
            };
            for workspace in keys {
                let config = match CiConfig::of_workspace(&lock(&s.db), &workspace.key) {
                    Ok(Some(config)) => config,
                    Ok(None) => continue,
                    Err(e) => {
                        tracing::info!("overlordd: ci-main: {}: {}", workspace.key, e.message());
                        continue;
                    }
                };
                match self.once(s, &config).await {
                    Ok(CiOutcome::Idle | CiOutcome::Green) => {}
                    Ok(outcome) => {
                        tracing::info!("overlordd: ci-main: {}: {outcome:?}", workspace.key);
                    }
                    Err(e) => {
                        tracing::info!("overlordd: ci-main: {}: {}", workspace.key, e.message());
                    }
                }
            }
            Ok(())
        })
    }
}
