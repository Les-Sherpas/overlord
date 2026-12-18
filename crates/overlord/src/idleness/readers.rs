//! What the engine ([`super::engine`]) reads that nothing else read yet: the checks on a merge commit, the state of a
//! GitHub Actions run, and the reviewer's current task. Slice W of docs/plans/2026-12-17-agent-idleness.md owns this
//! file.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use overlord_core::version::RELEASE_REPO;
use overlord_db::Db;
use serde::Deserialize;

use crate::github_app::daemon::{DaemonGithub, GhAuth};
use crate::merge::gh::{Env, call_with};
use crate::store::tickets::open_of_session;
use crate::upgrade::release;

/// Where the checks on a commit stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChecksVerdict {
    /// At least one check has not finished, none failed.
    Pending,
    /// Every check passed (or the commit has none: GitHub registers checks at the push, long before a merge is read).
    Passed,
    /// One failed: its name.
    Failed(String),
}

/// How a GitHub Actions run stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Passed,
    /// It completed without success: `<run name> <conclusion>`.
    Failed(String),
}

async fn gh_json<T: for<'de> Deserialize<'de>>(
    exec: &dyn Exec,
    env: &Env,
    path: &str,
) -> Result<T, Error> {
    let call = call_with(&["gh", "api", path], env);
    let ran = exec.run_async(&call).await;
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&ran.err)
        )));
    }
    serde_json::from_str(&ran.out)
        .map_err(|e| Error::internal(format!("gh api {path}: malformed reply: {e}")))
}

#[derive(Deserialize)]
struct CheckRuns {
    #[serde(default)]
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckRun {
    name: String,
    status: String,
    conclusion: Option<String>,
    completed_at: Option<String>,
}

impl CheckRun {
    /// `completed`, or carrying a conclusion or a completion time whatever its status says.
    fn finished(&self) -> bool {
        self.status == "completed" || self.conclusion.is_some() || self.completed_at.is_some()
    }
}

#[derive(Deserialize)]
struct CombinedStatus {
    #[serde(default)]
    statuses: Vec<StatusContext>,
}

#[derive(Deserialize)]
struct StatusContext {
    context: String,
    state: String,
}

/// A conclusion that makes a check run fail.
fn failing_conclusion(conclusion: &str) -> bool {
    matches!(
        conclusion,
        "failure" | "timed_out" | "cancelled" | "startup_failure" | "action_required"
    )
}

fn verdict_of(runs: &CheckRuns, statuses: &CombinedStatus) -> ChecksVerdict {
    let failed = runs
        .check_runs
        .iter()
        .find(|r| r.finished() && r.conclusion.as_deref().is_some_and(failing_conclusion))
        .map(|r| r.name.clone())
        .or_else(|| {
            statuses
                .statuses
                .iter()
                .find(|s| matches!(s.state.as_str(), "failure" | "error"))
                .map(|s| s.context.clone())
        });
    if let Some(name) = failed {
        return ChecksVerdict::Failed(name);
    }
    let unfinished = runs.check_runs.iter().any(|r| !r.finished())
        || statuses.statuses.iter().any(|s| s.state == "pending");
    if unfinished {
        ChecksVerdict::Pending
    } else {
        ChecksVerdict::Passed
    }
}

/// The check runs and commit statuses of `sha` in `repo` (`owner/name`): one failure fails, else any unfinished one is
/// pending, else they passed. `env` is the reader's identity (`merge::attach::repo_auth`).
pub async fn commit_checks(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    sha: &str,
) -> Result<ChecksVerdict, Error> {
    let runs: CheckRuns = gh_json(
        exec,
        env,
        &format!("repos/{repo}/commits/{sha}/check-runs?per_page=100"),
    )
    .await?;
    let statuses: CombinedStatus =
        gh_json(exec, env, &format!("repos/{repo}/commits/{sha}/status")).await?;
    Ok(verdict_of(&runs, &statuses))
}

#[derive(Deserialize)]
struct Run {
    #[serde(default)]
    name: Option<String>,
    status: String,
    conclusion: Option<String>,
}

/// GitHub Actions run `run_id` of `repo` (`owner/name`): running until it completes, then its conclusion.
pub async fn run_status(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    run_id: u64,
) -> Result<RunStatus, Error> {
    let run: Run = gh_json(exec, env, &format!("repos/{repo}/actions/runs/{run_id}")).await?;
    if run.status != "completed" {
        return Ok(RunStatus::Running);
    }
    Ok(match run.conclusion.as_deref() {
        Some("success" | "neutral" | "skipped") => RunStatus::Passed,
        other => RunStatus::Failed(format!(
            "{} {}",
            run.name.as_deref().unwrap_or("run"),
            other.unwrap_or("ended without a conclusion")
        )),
    })
}

/// The ticket `session` works on now: the head of its queue, what `WaitingKind::Queued` reads. `None` for a session
/// with no open ticket (or no session at all).
pub fn reviewer_head(db: &Db, key: &str, session: &str) -> Result<Option<String>, Error> {
    Ok(open_of_session(db, key, session)?
        .into_iter()
        .next()
        .map(|t| t.slug))
}

/// Whether Les-Sherpas/overlord has `sha` as a commit (GitHub's commits API), read as `app` first when given: the only
/// shas an `overlord-live` card can ever see.
pub fn sha_in_overlord(exec: &dyn Exec, app: Option<&GhAuth>, sha: &str) -> bool {
    release::commit_exists(exec, app, sha)
}

/// A 7 to 40 hex digit commit sha (any case).
pub fn is_sha(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "TS's `^[^/]+\\.md$` is case-sensitive"
)]
/// Files no deploy carries: tests, docs, CI and lint config.
fn runs_nowhere(file: &str) -> bool {
    ["test/", "tests/", "docs/", ".github/"]
        .iter()
        .any(|dir| file.starts_with(dir))
        || (file.ends_with(".md") && !file.contains('/'))
        || file.ends_with(".test.ts")
        || file.ends_with(".test.tsx")
        || file == ".gitignore"
        || file == "biome.jsonc"
}

/// Where an overlord commit runs once merged (`ship.ts`'s `classify`): `none` when it only changes files no deploy
/// carries, else the installed image.
fn ships_in_image(files: &[String]) -> bool {
    !files.iter().all(|file| runs_nowhere(file))
}

/// Where a commit runs: the commit the installed release was built from (`ShipDeps`), read once per pass; GitHub
/// answers what a commit changes and whether that commit is in it, read as overlordd's GitHub App when it is installed
/// on overlord's repository, else with the tokens `env` gives.
#[derive(Debug, Clone)]
pub(crate) struct Ship {
    pin: Option<String>,
    app: Option<GhAuth>,
}

impl Ship {
    pub(crate) async fn of(env: &overlord_core::Env, github: &DaemonGithub) -> Ship {
        let app = match github.app_auth(RELEASE_REPO).await {
            Ok(app) => app,
            Err(e) => {
                tracing::info!("idleness: GitHub App: {}", e.message());
                None
            }
        };
        Ship {
            pin: overlord_core::version::read_pin(&overlord_core::version::version_file(env))
                .commit,
            app,
        }
    }

    /// Whether `sha` runs where it ships: an image commit once the installed release contains it (GitHub's compare
    /// of `sha` with the installed commit), anything else at once.
    fn runs_at(&self, exec: &dyn Exec, image: bool, sha: &str) -> bool {
        if !image {
            return true;
        }
        let Some(pin) = &self.pin else {
            return false;
        };
        release::contains(exec, self.app.as_ref(), pin, sha) == Some(true)
    }

    /// Whether an overlord commit runs where it ships; none when GitHub cannot say what it changes. Blocking: GitHub
    /// is asked through `exec`.
    pub(crate) fn sha_live(&self, exec: &dyn Exec, sha: &str) -> Option<bool> {
        let files = release::files_of(exec, self.app.as_ref(), sha)?;
        Some(self.runs_at(exec, ships_in_image(&files), sha))
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_core::exec::{FakeExec, Ran};
    use overlord_db::testdb;
    use rusqlite::params;

    const SHA: &str = "67516a8f00000000000000000000000000000000";

    fn checks_exec(runs: &str, status: &str) -> FakeExec {
        FakeExec::new()
            .on(
                &format!("repos/o/r/commits/{SHA}/check-runs"),
                Ran::ok(runs.to_owned()),
            )
            .on(
                &format!("repos/o/r/commits/{SHA}/status"),
                Ran::ok(status.to_owned()),
            )
    }

    async fn verdict(runs: &str, status: &str) -> ChecksVerdict {
        commit_checks(&checks_exec(runs, status), &[], "o/r", SHA)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_commit_with_an_unfinished_check_run_is_pending() {
        let runs = r#"{"total_count":2,"check_runs":[
            {"name":"rust","status":"completed","conclusion":"success"},
            {"name":"web","status":"in_progress","conclusion":null}]}"#;
        assert_eq!(
            verdict(runs, r#"{"state":"pending","statuses":[]}"#).await,
            ChecksVerdict::Pending
        );
    }

    #[tokio::test]
    async fn a_commit_whose_runs_and_statuses_all_pass_has_passed() {
        let runs = r#"{"check_runs":[
            {"name":"rust","status":"completed","conclusion":"success"},
            {"name":"docs","status":"completed","conclusion":"skipped"}]}"#;
        let status =
            r#"{"state":"success","statuses":[{"context":"ci/legacy","state":"success"}]}"#;
        assert_eq!(verdict(runs, status).await, ChecksVerdict::Passed);
    }

    #[tokio::test]
    async fn a_failed_check_run_fails_the_commit_by_name_even_with_another_pending() {
        let runs = r#"{"check_runs":[
            {"name":"web","status":"in_progress","conclusion":null},
            {"name":"rust","status":"completed","conclusion":"failure"}]}"#;
        assert_eq!(
            verdict(runs, r#"{"statuses":[]}"#).await,
            ChecksVerdict::Failed("rust".to_owned())
        );
    }

    #[tokio::test]
    async fn a_failed_commit_status_fails_it_and_a_pending_one_holds_it() {
        let runs =
            r#"{"check_runs":[{"name":"rust","status":"completed","conclusion":"success"}]}"#;
        assert_eq!(
            verdict(
                runs,
                r#"{"statuses":[{"context":"ci/legacy","state":"error"}]}"#
            )
            .await,
            ChecksVerdict::Failed("ci/legacy".to_owned())
        );
        assert_eq!(
            verdict(
                runs,
                r#"{"statuses":[{"context":"ci/legacy","state":"pending"}]}"#
            )
            .await,
            ChecksVerdict::Pending
        );
    }

    #[tokio::test]
    async fn a_gh_failure_is_an_error_naming_the_path() {
        let exec = FakeExec::new().otherwise(Ran::code(1).with_err("HTTP 404".to_owned()));
        let err = commit_checks(&exec, &[], "o/r", SHA).await.unwrap_err();
        assert!(err.message().contains("HTTP 404"), "{}", err.message());
        assert!(err.message().contains("check-runs"), "{}", err.message());
    }

    #[tokio::test]
    async fn a_run_is_running_until_it_completes_then_passes_or_fails_by_conclusion() {
        let run = |json: &str| {
            let exec = FakeExec::new().on("actions/runs/9", Ran::ok(json.to_owned()));
            async move { run_status(&exec, &[], "o/r", 9).await.unwrap() }
        };
        assert_eq!(
            run(r#"{"name":"deploy","status":"in_progress","conclusion":null}"#).await,
            RunStatus::Running
        );
        assert_eq!(
            run(r#"{"name":"deploy","status":"queued","conclusion":null}"#).await,
            RunStatus::Running
        );
        assert_eq!(
            run(r#"{"name":"deploy","status":"completed","conclusion":"success"}"#).await,
            RunStatus::Passed
        );
        assert_eq!(
            run(r#"{"name":"deploy","status":"completed","conclusion":"cancelled"}"#).await,
            RunStatus::Failed("deploy cancelled".to_owned())
        );
    }

    #[test]
    fn the_reviewers_current_task_is_the_head_of_its_queue_and_moves_with_it() {
        const KEY: &str = "/test/readers";
        const T0: f64 = 1_800_000_000.0;
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, 'Rev', 'worker', ?)",
                params![KEY, T0],
            )
            .unwrap();
        for (slug, at) in [("one", T0), ("two", T0 + 1.0)] {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, 'Rev', ?)",
                    params![KEY, slug, at],
                )
                .unwrap();
        }
        // Two open tickets: the reviewed one is the head.
        assert_eq!(
            reviewer_head(&db, KEY, "Rev").unwrap().as_deref(),
            Some("one")
        );
        // Its head moves on when the first closes.
        db.conn()
            .execute(
                "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug='one'",
                params![T0 + 5.0, KEY],
            )
            .unwrap();
        assert_eq!(
            reviewer_head(&db, KEY, "Rev").unwrap().as_deref(),
            Some("two")
        );
        assert_eq!(reviewer_head(&db, KEY, "Nobody").unwrap(), None);
    }
}
