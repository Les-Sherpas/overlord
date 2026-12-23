//! The daemon's [`HeadReviewer`]: omp's own reviewer (the bundled `reviewer` agent `/review` runs), headless, on a
//! checkout of the exact head. Delegated to omp: overlord only fetches the head, runs `omp -p` and stores the verdict.
//!
//! - The checkout: a fresh directory under the tmp dir, `git init`, then a depth-1 fetch of the head and of its merge
//!   base with its base (GitHub's compare), as the account overlordd reads the repository with, the head checked out
//!   detached. No local checkout of the repository is needed, so any node reviews any repository. Dropped (deleted)
//!   when the review ends, killed or not.
//! - The run: `omp -p`, contained like overlord's other one-shot runs (overlord's agent dir, no profile, no vault), no
//!   session, skill, rule, context file, extension, LSP or MCP server (an overlay allows none), no overlord identity
//!   or GitHub token in its environment, the one tool `task`: it calls the `reviewer` agent once over `git diff
//!   <merge base> <head>` and yields the reviewer's verdict under `--output-schema` ([`OUTPUT_SCHEMA`]). The
//!   reviewer reads and runs read-only git commands in the checkout; omp's session overlay (`omp::OVERLAY`) sets its
//!   model and request budget as in a session. `--max-time` and the call's timeout bound it; dropping the run kills
//!   its process group.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error};

use super::job::{HeadReviewer, ReviewAsk, Verdict};
use crate::github_app::daemon::GhAuth;
use crate::merge::attach::repo_auth;
use crate::model::{json_reply, model_failed};
use crate::omp::{Contained, contained, omp_not_found, omp_program};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::rpc::backend::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::swarm::Swarm;

/// How long one review may run (`--max-time`); the call gets [`CALL_GRACE`] more to exit.
pub const RUN_TIMEOUT: Duration = Duration::from_mins(20);
const CALL_GRACE: Duration = Duration::from_secs(60);
/// How long the fetch of the head may take.
const FETCH_TIMEOUT: Duration = Duration::from_mins(10);
/// The agent name the run carries, so its usage can be told apart.
const AGENT_NAME: &str = "push-review";
/// Load no MCP server: the name matches none.
const NO_MCP_OVERLAY: &str = "mcp:\n  allowedServers: [\"push-review-none\"]\n";
/// The variables that name a session to overlordd, open its API or carry a GitHub token: the run never has them.
const WITHOUT: [&str; 6] = [
    "OVERLORD_SESSION",
    "OVERLORD_KEY",
    "OVERLORD_TOKEN",
    "OVERLORD_URL",
    "GH_TOKEN",
    "GITHUB_TOKEN",
];
/// The verdict omp yields (JTD): omp's reviewer's own output fields.
pub const OUTPUT_SCHEMA: &str = r#"{"properties":{"overall_correctness":{"enum":["correct","incorrect"]},"explanation":{"type":"string"}},"optionalProperties":{"findings":{"elements":{"properties":{"title":{"type":"string"},"body":{"type":"string"},"priority":{"type":"uint8"}},"optionalProperties":{"file_path":{"type":"string"},"line_start":{"type":"uint32"}}}}}}"#;

/// omp's reviewer, run as overlordd's `exec`.
#[derive(Debug, Clone)]
pub struct OmpReviewer {
    exec: Arc<dyn Exec>,
}

impl OmpReviewer {
    pub fn new(exec: Arc<dyn Exec>) -> OmpReviewer {
        OmpReviewer { exec }
    }
}

impl HeadReviewer for OmpReviewer {
    fn review<'a>(&'a self, s: &'a Swarm, ask: &'a ReviewAsk) -> BoxFuture<'a, Verdict> {
        Box::pin(async move {
            let auth = repo_auth(&s.db, &self.exec, &s.github, &ask.key, &ask.repo).await?;
            let launch = RoleLaunch::read(&s.db(), &ask.key, Profile::Worker)?;
            let (model, exact) = launch.launch_with_provenance(&s.env).await?;
            if exact && let Some(choice) = &model {
                let picker = crate::catalog::load_bare_picker_catalog(&s.env)
                    .await
                    .map_err(|why| Error::refused(why.to_string()))?;
                crate::swarm::models::check_choice_in_picker(&picker, choice)?;
            }
            let dir = tempfile::Builder::new()
                .prefix("overlord-review-")
                .tempdir_in(s.env.tmpdir())
                .map_err(|e| {
                    Error::internal(format!("a directory for the review checkout: {e}"))
                })?;
            let checkout = dir.path().join("repo");
            let fetcher = Arc::clone(&self.exec);
            let (fetch_ask, fetch_dir) = (ask.clone(), checkout.clone());
            let merge_base = tokio::task::spawn_blocking(move || {
                check_out(fetcher.as_ref(), &auth, &fetch_ask, &fetch_dir)
            })
            .await
            .map_err(Error::internal)??;
            let meta = dir.path().join("meta");
            std::fs::create_dir_all(&meta).map_err(|e| Error::io(&meta, &e))?;
            let files = RunFiles::write(&meta)?;
            let call = omp_call(
                &s.env,
                &files,
                model.as_ref(),
                &checkout,
                &prompt(ask, &merge_base),
            );
            let ran = self.exec.run_async(&call).await;
            if ran.program_missing() {
                return Err(model_failed(omp_not_found(&omp_program(&s.env))));
            }
            if ran.timed_out {
                return Err(model_failed(format!(
                    "omp's reviewer did not end within {RUN_TIMEOUT:?}"
                )));
            }
            if ran.code != 0 {
                return Err(model_failed(format!(
                    "omp's reviewer: {}",
                    crate::model::failure_reason(&ran.err, ran.code)
                )));
            }
            parse_verdict(&ran.out)
        })
    }
}

/// The run's overlays and schema, written beside the checkout so the reviewer's `git status` stays clean.
struct RunFiles {
    session_overlay: String,
    no_mcp_overlay: String,
    schema: String,
}

impl RunFiles {
    fn write(dir: &Path) -> Result<RunFiles, Error> {
        let write = |name: &str, text: &str| -> Result<String, Error> {
            let path = dir.join(name);
            std::fs::write(&path, text).map_err(|e| Error::io(&path, &e))?;
            Ok(path.to_string_lossy().into_owned())
        };
        Ok(RunFiles {
            session_overlay: write("session.yml", crate::omp::OVERLAY)?,
            no_mcp_overlay: write("no-mcp.yml", NO_MCP_OVERLAY)?,
            schema: write("verdict.schema.json", OUTPUT_SCHEMA)?,
        })
    }
}

/// `git` in `dir` as `auth` (its `GH_TOKEN`, through gh's credential helper), never prompting.
fn git(dir: &Path, auth: &GhAuth, args: &[&str]) -> Call {
    let call = Call::new(
        ["git", "-C"]
            .into_iter()
            .map(str::to_owned)
            .chain(std::iter::once(dir.to_string_lossy().into_owned()))
            .chain(
                [
                    "-c",
                    "credential.helper=",
                    "-c",
                    "credential.helper=!gh auth git-credential",
                ]
                .into_iter()
                .map(str::to_owned),
            )
            .chain(args.iter().map(|a| (*a).to_owned())),
    )
    .env_add("GIT_TERMINAL_PROMPT", "0")
    .timeout(FETCH_TIMEOUT);
    auth.env().iter().fold(call, |call, (name, value)| {
        call.env_add(name, value.clone())
    })
}

fn run_step(exec: &dyn Exec, call: &Call, what: &str) -> Result<String, Error> {
    let ran = exec.run(call);
    if ran.code != 0 || ran.timed_out {
        return Err(Error::internal(format!(
            "review checkout: {what}: {}",
            crate::model::failure_reason(&ran.err, ran.code)
        )));
    }
    Ok(ran.out.trim().to_owned())
}

/// Fetch `ask`'s head and its merge base with its base into `dir`, the head checked out detached; the merge base.
fn check_out(exec: &dyn Exec, auth: &GhAuth, ask: &ReviewAsk, dir: &Path) -> Result<String, Error> {
    let compare = format!("repos/{}/compare/{}...{}", ask.repo, ask.base, ask.sha);
    let base_call = auth.env().iter().fold(
        Call::new(["gh", "api", &compare, "--jq", ".merge_base_commit.sha"]),
        |call, (name, value)| call.env_add(name, value.clone()),
    );
    let merge_base = run_step(exec, &base_call, "the merge base")?;
    if merge_base.is_empty() {
        return Err(Error::internal(format!(
            "review checkout: GitHub named no merge base of {} with {}",
            ask.sha, ask.base
        )));
    }
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
    run_step(exec, &git(dir, auth, &["init", "-q"]), "git init")?;
    let url = format!("https://github.com/{}.git", ask.repo);
    run_step(
        exec,
        &git(dir, auth, &["remote", "add", "origin", &url]),
        "git remote add",
    )?;
    run_step(
        exec,
        &git(
            dir,
            auth,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "--depth=1",
                "origin",
                &ask.sha,
                &merge_base,
            ],
        ),
        "git fetch",
    )?;
    run_step(
        exec,
        &git(
            dir,
            auth,
            &[
                "-c",
                "advice.detachedHead=false",
                "checkout",
                "-q",
                "--detach",
                &ask.sha,
            ],
        ),
        "git checkout",
    )?;
    Ok(merge_base)
}

/// The run's instructions: call the reviewer once over the head's diff, yield its verdict unchanged.
fn prompt(ask: &ReviewAsk, merge_base: &str) -> String {
    format!(
        "Review pull request {repo}#{pr} at its head {sha}: the working directory is a checkout of that head.\n\n\
         Call the `task` tool once, with `agent: \"reviewer\"` and this assignment: review the patch `git diff \
         {merge_base} {sha}` (what the pull request changes against its base `{base}`); read the repository's \
         AGENTS.md first when it has one, for its conventions.\n\n\
         Then yield the reviewer's verdict unchanged: `overall_correctness`, `explanation`, and every finding it \
         reported (`title`, `body`, `priority` 0-3, `file_path`, `line_start`). Do not review the change yourself, \
         edit anything or run anything else.",
        repo = ask.repo,
        pr = ask.pr,
        sha = ask.sha,
        base = ask.base,
    )
}

/// `omp -p` in `checkout`, contained and bare but for the `task` tool, its verdict under `--output-schema`.
fn omp_call(
    env: &Env,
    files: &RunFiles,
    model: Option<&SessionModel>,
    checkout: &Path,
    prompt: &str,
) -> Call {
    let mut argv = vec![
        omp_program(env),
        "--config".to_owned(),
        files.session_overlay.clone(),
        "--config".to_owned(),
        files.no_mcp_overlay.clone(),
    ];
    argv.extend(
        [
            "-p",
            "--no-session",
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-extensions",
            "--no-lsp",
            "--no-title",
            "--tools",
            "task",
            "--agent-name",
            AGENT_NAME,
        ]
        .map(str::to_owned),
    );
    argv.extend([
        "--output-schema".to_owned(),
        files.schema.clone(),
        "--max-time".to_owned(),
        RUN_TIMEOUT.as_secs().to_string(),
    ]);
    if let Some(model) = model {
        argv.extend(["--model".to_owned(), model.model.clone()]);
        if let Some(effort) = &model.thinking {
            argv.extend(["--thinking".to_owned(), effort.clone()]);
        }
    }
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new(argv)
        .cwd(checkout)
        .stdin(prompt.to_owned())
        .timeout(RUN_TIMEOUT + CALL_GRACE);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset.into_iter().chain(WITHOUT.map(str::to_owned)) {
        call = call.env_remove(name);
    }
    call
}

/// The verdict omp yielded on stdout.
pub fn parse_verdict(stdout: &str) -> Result<Verdict, Error> {
    let value = json_reply(stdout)?;
    serde_json::from_value(value).map_err(|e| {
        model_failed(format!(
            "omp's reviewer yielded no verdict ({e}): {}",
            stdout.chars().take(300).collect::<String>()
        ))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn the_reviewer_launches_on_the_selected_model_and_effort_without_rewriting_its_id() {
        let files = RunFiles {
            session_overlay: "/synthetic/session.yml".to_owned(),
            no_mcp_overlay: "/synthetic/no-mcp.yml".to_owned(),
            schema: "/synthetic/verdict.schema.json".to_owned(),
        };
        let selection = SessionModel {
            model: "openrouter/model:high".to_owned(),
            thinking: Some("auto".to_owned()),
        };
        let call = omp_call(
            &Env::empty(),
            &files,
            Some(&selection),
            Path::new("/synthetic/repo"),
            "Review",
        );
        assert!(
            call.argv
                .windows(4)
                .any(|args| args == ["--model", "openrouter/model:high", "--thinking", "auto"])
        );
    }

    #[test]
    fn a_yielded_verdict_with_findings_parses_and_counts_only_p0_to_p2_as_blocking() {
        let v = parse_verdict(
            r#"{"overall_correctness":"incorrect","explanation":"two bugs","findings":[
                {"title":"a","body":"b","priority":1,"file_path":"m.py","line_start":3},
                {"title":"c","body":"d","priority":3}]}"#,
        )
        .unwrap();
        assert_eq!(v.findings.len(), 2);
        assert_eq!(v.blocking().len(), 1);
        assert_eq!(v.findings[0].file_path.as_deref(), Some("m.py"));
    }

    #[test]
    fn a_verdict_without_findings_is_clean() {
        let v = parse_verdict(r#"{"overall_correctness":"correct","explanation":"fine"}"#).unwrap();
        assert_eq!(v.blocking().len(), 0);
    }

    #[test]
    fn output_that_is_no_verdict_is_an_error_naming_it() {
        let e = parse_verdict(r#"{"answer": 42}"#).unwrap_err();
        assert!(e.message().contains("no verdict"), "{}", e.message());
    }
}
