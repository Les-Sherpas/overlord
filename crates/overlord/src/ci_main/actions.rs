//! What overlordd asks of GitHub Actions itself, through `gh` as the repository's `gh` account (the token in `env`,
//! never the host's active one): verify a run's attempt and jobs, restart it, and read failed jobs' logs.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use serde::{Deserialize, de::DeserializeOwned};

use super::body::excerpt;
use super::github::{Check, CheckState, RunRef, actions_link};
use crate::merge::gh::{call_with, http_reply};

/// A run's jobs, as `gh api repos/<repo>/actions/runs/<id>/jobs` answers.
#[derive(Deserialize)]
struct JobsJson {
    #[serde(default)]
    jobs: Vec<JobJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobJson {
    id: u64,
    name: String,
    conclusion: Option<String>,
    #[serde(rename = "head_sha")]
    head_sha: Option<String>,
    #[serde(default)]
    steps: Vec<StepJson>,
}

#[derive(Deserialize)]
struct StepJson {
    name: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct RunJson {
    id: u64,
    head_sha: String,
    run_attempt: std::num::NonZeroU64,
    status: String,
    conclusion: Option<String>,
    repository: RepositoryJson,
}

#[derive(Deserialize)]
struct RepositoryJson {
    full_name: String,
}

pub(super) struct Completed {
    pub attempt: RunRef,
    pub failed: bool,
}

pub(super) async fn completed_attempt(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    sha: &str,
    run_id: u64,
) -> Result<Option<Completed>, Error> {
    let path = format!("repos/{repo}/actions/runs/{run_id}");
    let run: RunJson = get(exec, env, &path, &[]).await?;
    if run.id != run_id
        || !run.repository.full_name.eq_ignore_ascii_case(repo)
        || run.head_sha != sha
        || run.status != "completed"
    {
        return Ok(None);
    }
    let Some(conclusion) = run
        .conclusion
        .as_deref()
        .and_then(CheckState::completed)
        .filter(|state| *state != CheckState::Pending)
    else {
        return Ok(None);
    };
    Ok(Some(Completed {
        attempt: RunRef {
            run_id,
            attempt: run.run_attempt.get(),
        },
        failed: conclusion.red(),
    }))
}

#[derive(Deserialize)]
struct AttemptPage {
    jobs: Vec<AttemptJob>,
}

#[derive(Deserialize)]
struct AttemptJob {
    #[serde(flatten)]
    job: JobJson,
    run_id: u64,
    run_attempt: Option<u64>,
    head_sha: String,
    status: String,
}

pub(super) struct AttemptJobs {
    run: RunRef,
    pages: Vec<AttemptPage>,
}

pub(super) async fn attempt_jobs(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    sha: &str,
    run: RunRef,
) -> Result<Option<AttemptJobs>, Error> {
    let path = format!(
        "repos/{repo}/actions/runs/{}/attempts/{}/jobs?per_page=100",
        run.run_id, run.attempt,
    );
    let pages: Vec<AttemptPage> = get(exec, env, &path, &["--paginate", "--slurp"]).await?;
    if pages.iter().flat_map(|page| &page.jobs).any(|job| {
        job.run_id != run.run_id
            || job.head_sha != sha
            || job
                .run_attempt
                .is_some_and(|attempt| attempt != run.attempt)
    }) {
        return Ok(None);
    }
    Ok(Some(AttemptJobs { run, pages }))
}

impl AttemptJobs {
    fn matching(&self, repo: &str, check: &Check, allow_run_only: bool) -> Option<&JobJson> {
        let (link_repo, linked, job_id) = actions_link(&check.url)?;
        if !repo.eq_ignore_ascii_case(link_repo) || linked.run_id != self.run.run_id {
            return None;
        }
        if job_id.is_none()
            && linked.attempt != self.run.attempt
            && !(allow_run_only && linked.attempt == 0)
        {
            return None;
        }
        let mut jobs = self.pages.iter().flat_map(|page| &page.jobs).filter(|row| {
            let job = &row.job;
            if let Some(id) = job_id {
                job.id == id
            } else {
                job.name == check.name
                    || check
                        .name
                        .split_once(" / ")
                        .is_some_and(|(_, name)| job.name == name)
            }
        });
        let row = jobs.next()?;
        if jobs.next().is_some()
            || row.status != "completed"
            || row
                .job
                .conclusion
                .as_deref()
                .and_then(CheckState::completed)
                != Some(check.state)
        {
            return None;
        }
        Some(&row.job)
    }

    /// The first verified attempt can identify a run-only check by name. That same URL cannot show
    /// that a later rollup belongs to a newer attempt, so reconciliation uses `job_id` instead.
    pub(super) fn baseline_job_id(&self, repo: &str, check: &Check) -> Option<u64> {
        self.matching(repo, check, true).map(|job| job.id)
    }

    pub(super) fn job_id(&self, repo: &str, check: &Check) -> Option<u64> {
        self.matching(repo, check, false).map(|job| job.id)
    }

    /// A failed workflow can have a green gate. Only exact, completed non-gating release
    /// checks explain that failure; a missing or stale failed job cannot.
    pub(super) fn failures_are_non_gating(
        &self,
        repo: &str,
        commit: &super::github::Commit,
    ) -> bool {
        let mut failed_jobs = self
            .pages
            .iter()
            .flat_map(|page| &page.jobs)
            .filter(|row| {
                row.job
                    .conclusion
                    .as_deref()
                    .and_then(CheckState::completed)
                    .is_some_and(CheckState::red)
            })
            .peekable();
        failed_jobs.peek().is_some()
            && failed_jobs.all(|row| {
                commit
                    .failed_release_checks()
                    .any(|check| self.job_id(repo, check) == Some(row.job.id))
            })
    }

    pub(super) async fn log(
        &self,
        exec: &dyn Exec,
        env: &[(String, String)],
        repo: &str,
        check: &Check,
        lines: usize,
    ) -> (Option<String>, String) {
        match self.matching(repo, check, false) {
            Some(job) => job_log(exec, env, repo, job, lines).await,
            None => (
                None,
                "(log unavailable: the attempt lists no failed job for this check)".to_owned(),
            ),
        }
    }
}

/// Case-insensitive: the check-run GraphQL spells conclusions `FAILURE`, the Actions jobs REST API `failure`.
fn failed(conclusion: Option<&str>) -> bool {
    conclusion.is_some_and(|conclusion| {
        conclusion.eq_ignore_ascii_case("cancelled")
            || CheckState::completed(conclusion).is_some_and(CheckState::red)
    })
}

/// The job name a check's rollup name shows: `main / rust` is the job `rust`, a name with no workflow prefix is its
/// own.
fn job_name(check_name: &str) -> &str {
    match check_name.rsplit_once(" / ") {
        Some((_, job)) => job,
        None => check_name,
    }
}

pub(super) enum RestartSubmission {
    Accepted,
    Rejected(Error),
    Uncertain(Error),
}

#[derive(Deserialize)]
struct GitHubRejection {
    message: String,
}

/// Restart only failed jobs and their dependents: a rerun keeps the run id and posts a higher attempt.
pub(super) async fn restart(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    run_id: u64,
) -> RestartSubmission {
    let path = format!("repos/{repo}/actions/runs/{run_id}/rerun-failed-jobs");
    let argv = [
        "gh",
        "api",
        "--hostname",
        "github.com",
        "--method",
        "POST",
        "--include",
        &path,
    ];
    let ran = exec.run_async(&call_with(&argv, env)).await;
    let reply = http_reply(&ran.out);
    let status = reply.as_ref().map(|reply| reply.status);
    if !ran.timed_out && !ran.aborted && ran.code == 0 && status == Some(201) {
        return RestartSubmission::Accepted;
    }
    let context = format!("gh api rerun-failed-jobs {run_id} ({repo})");
    // Exec can retain partial output on timeout/abort, and the resulting exit code need not be gh's.
    if ran.timed_out || ran.aborted {
        let reason = if ran.timed_out {
            "timed out"
        } else {
            "aborted"
        };
        return RestartSubmission::Uncertain(Error::internal(format!("{context}: {reason}")));
    }
    // gh --include prints headers before reading the body. Require GitHub's request ID and a complete
    // JSON error response: a proxy's bare 403 or a disconnect after headers is not proof of rejection.
    if ran.code == 1
        && let Some(reply) = reply
        && reply.status == 403
        && reply
            .header("x-github-request-id")
            .is_some_and(|id| !id.is_empty())
        && let Ok(rejection) = serde_json::from_str::<GitHubRejection>(reply.body)
        && !rejection.message.is_empty()
    {
        return RestartSubmission::Rejected(Error::internal(format!(
            "{context}: HTTP 403: {}",
            rejection.message
        )));
    }
    let status = status.map_or_else(
        || "no HTTP response".to_owned(),
        |code| format!("HTTP {code}"),
    );
    RestartSubmission::Uncertain(Error::internal(format!(
        "{context}: {status} (exit {}): {}",
        ran.code,
        js_trim(&ran.err)
    )))
}

/// The failed job of `check_name` in the run `run_id` of `repo` and at most `lines` lines of its failed step's log
/// around its cause ([`excerpt`]), read from GitHub Actions; what could not be read is said instead of the log, and
/// no step is named.
pub async fn failed_job_log(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    run_id: u64,
    check_name: &str,
    lines: usize,
) -> (Option<String>, String) {
    failed_job_log_for_id(exec, env, repo, run_id, check_name, None, lines).await
}

#[derive(Clone, Copy)]
pub(crate) struct ExactJob<'a> {
    pub run_id: u64,
    pub job_id: u64,
    pub head: &'a str,
}

/// The immutable job named by a check URL in the expected repository. A run or attempt URL is not a job.
pub(crate) fn exact_job<'a>(repo: &str, check_url: &str, head: &'a str) -> Option<ExactJob<'a>> {
    let (observed_repo, run, job) = actions_link(check_url)?;
    observed_repo
        .eq_ignore_ascii_case(repo)
        .then_some(ExactJob {
            run_id: run.run_id,
            job_id: job?,
            head,
        })
}

/// When `expected_job` is supplied, the run must contain the exact failed job on the expected head.
pub(crate) async fn failed_job_log_for_id(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    run_id: u64,
    check_name: &str,
    expected_job: Option<ExactJob<'_>>,
    lines: usize,
) -> (Option<String>, String) {
    if run_id == 0 {
        return (
            None,
            "(log unavailable: the check links no Actions run.)".to_owned(),
        );
    }
    let jobs = match jobs_of(exec, env, repo, run_id).await {
        Ok(jobs) => jobs,
        Err(e) => return (None, format!("(log unavailable: {})", e.message())),
    };
    let Some(job) = matching_failed_job(&jobs.jobs, check_name, expected_job) else {
        return (
            None,
            "(log unavailable: the run lists no failed job for this check)".to_owned(),
        );
    };
    job_log(exec, env, repo, job, lines).await
}

fn matching_failed_job<'a>(
    jobs: &'a [JobJson],
    check_name: &str,
    expected_job: Option<ExactJob<'_>>,
) -> Option<&'a JobJson> {
    let wanted = job_name(check_name);
    jobs.iter().find(|job| {
        expected_job.is_none_or(|expected| {
            expected.job_id == job.id && job.head_sha.as_deref() == Some(expected.head)
        }) && failed(job.conclusion.as_deref())
            && (job.name == wanted || job.name == check_name)
    })
}

async fn job_log(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    job: &JobJson,
    lines: usize,
) -> (Option<String>, String) {
    let step = job
        .steps
        .iter()
        .find(|s| failed(s.conclusion.as_deref()))
        .map(|s| s.name.clone());
    let path = format!("repos/{repo}/actions/jobs/{}/logs", job.id);
    // An Actions log is coloured, and gh refuses to print escape sequences without the flag; [`excerpt`] strips them.
    let ran = exec
        .run_async(&call_with(
            &["gh", "api", &path, "--allow-escape-sequences"],
            env,
        ))
        .await;
    let log = if ran.code != 0 {
        format!("(log unavailable: gh api {path}: {})", js_trim(&ran.err))
    } else {
        excerpt(&ran.out, lines)
    };
    (step, log)
}

async fn jobs_of(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    run_id: u64,
) -> Result<JobsJson, Error> {
    let path = format!("repos/{repo}/actions/runs/{run_id}/jobs");
    get(exec, env, &path, &[]).await
}

async fn get<T: DeserializeOwned>(
    exec: &dyn Exec,
    env: &[(String, String)],
    path: &str,
    flags: &[&str],
) -> Result<T, Error> {
    let argv: Vec<_> = ["gh", "api", path]
        .into_iter()
        .chain(flags.iter().copied())
        .collect();
    let ran = exec.run_async(&call_with(&argv, env)).await;
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&ran.err)
        )));
    }
    serde_json::from_str(&ran.out)
        .map_err(|e| Error::internal(format!("gh api {path}: malformed reply: {e}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn an_exact_job_link_never_selects_a_same_named_failure_from_a_rerun() {
        let jobs: JobsJson = serde_json::from_str(
            r#"{"jobs":[
                {"id":13,"name":"rust","conclusion":"failure","head_sha":"expected"},
                {"id":12,"name":"rust","conclusion":"failure","head_sha":"expected"},
                {"id":11,"name":"rust","conclusion":"failure","head_sha":"other"},
                {"id":10,"name":"rust","conclusion":"failure"}
            ]}"#,
        )
        .unwrap();
        let check_url = "https://github.com/O/R/actions/runs/99/job/12";
        let wanted = exact_job("o/r", check_url, "expected").unwrap();
        assert_eq!((wanted.run_id, wanted.job_id), (99, 12));
        assert_eq!(
            matching_failed_job(&jobs.jobs, "main / rust", Some(wanted)).map(|job| job.id),
            Some(12)
        );
        for job_id in [10, 11, 99] {
            let other = ExactJob { job_id, ..wanted };
            assert!(matching_failed_job(&jobs.jobs, "main / rust", Some(other)).is_none());
        }
        assert_eq!(
            matching_failed_job(&jobs.jobs, "main / rust", None).map(|job| job.id),
            Some(13)
        );
        assert!(exact_job("o/r", "https://github.com/o/r/actions/runs/99", "expected").is_none());
        assert!(
            exact_job(
                "o/r",
                "https://github.com/o/elsewhere/actions/runs/99/job/12",
                "expected"
            )
            .is_none()
        );
        assert!(
            exact_job(
                "o/r",
                "https://example.invalid/o/r/actions/runs/99/job/12",
                "expected"
            )
            .is_none()
        );
    }

    #[test]
    fn a_check_names_its_job_by_its_suffix() {
        assert_eq!(job_name("main / rust"), "rust");
        assert_eq!(job_name("release / please"), "please");
        assert_eq!(job_name("lint"), "lint");
    }
}
