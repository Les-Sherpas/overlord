//! What overlordd asks of GitHub Actions itself, through `gh` as the repository's `gh` account (the token in `env`,
//! never the host's active one): restart a failed run, read a failed job's failed step and its log. The verdict itself
//! comes from the check runs ([`super::github`]); these are only what they cannot give. The main-CI watch reads them
//! for a red main, the slots pass ([`crate::merge::ci_red`]) for a red pull request head.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use serde::Deserialize;

use super::body::excerpt;
use crate::merge::gh::call_with;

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
    #[serde(default)]
    steps: Vec<StepJson>,
}

#[derive(Deserialize)]
struct StepJson {
    name: String,
    conclusion: Option<String>,
}

/// Case-insensitive: the check-run GraphQL spells conclusions `FAILURE`, the Actions jobs REST API `failure`.
fn failed(conclusion: Option<&str>) -> bool {
    matches!(
        conclusion.map(str::to_ascii_uppercase).as_deref(),
        Some("FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE")
    )
}

/// The job name a check's rollup name shows: `main / rust` is the job `rust`, a name with no workflow prefix is its
/// own.
fn job_name(check_name: &str) -> &str {
    match check_name.rsplit_once(" / ") {
        Some((_, job)) => job,
        None => check_name,
    }
}

/// Restart the failed jobs of the run `run_id` of `repo`: a rerun keeps the run id and posts a higher attempt.
pub async fn restart(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    run_id: u64,
) -> Result<(), Error> {
    let argv = [
        "gh",
        "run",
        "rerun",
        &run_id.to_string(),
        "--failed",
        "--repo",
        repo,
    ];
    let ran = exec.run_async(&call_with(&argv, env)).await;
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh run rerun {run_id} ({repo}): {}",
            js_trim(&ran.err)
        )));
    }
    Ok(())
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
    let wanted = job_name(check_name);
    let Some(job) = jobs
        .jobs
        .iter()
        .find(|j| failed(j.conclusion.as_deref()) && (j.name == wanted || j.name == check_name))
    else {
        return (
            None,
            "(log unavailable: the run lists no failed job for this check)".to_owned(),
        );
    };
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
    let ran = exec.run_async(&call_with(&["gh", "api", &path], env)).await;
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
    fn a_check_names_its_job_by_its_suffix() {
        assert_eq!(job_name("main / rust"), "rust");
        assert_eq!(job_name("release / please"), "please");
        assert_eq!(job_name("lint"), "lint");
    }

    #[test]
    fn failed_conclusions_are_the_ones_a_rerun_answers() {
        assert!(failed(Some("FAILURE")));
        assert!(failed(Some("TIMED_OUT")));
        assert!(failed(Some("CANCELLED")));
        assert!(!failed(Some("SUCCESS")));
        assert!(!failed(Some("SKIPPED")));
        assert!(
            !failed(Some("stale")),
            "a superseded job is pending, not red"
        );
        assert!(!failed(None));
    }
}
