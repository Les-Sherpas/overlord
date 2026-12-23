//! One-shot model calls (navigator, footprint, natural-language cron): one prompt, one text answer, no tools or
//! session. Exact native selectors run through OMP's inference gateway; Mimic retains its contained print route.

pub(crate) mod gateway;
pub mod reply;
pub mod thinking;

use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error, RealExec};
use serde_json::{Value, json};

use crate::mimic::gateway::{EXPLAIN_TIMEOUT, explain_failure};
use crate::omp::{Contained, contained, omp_program};
use crate::rpc::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::swarm::models::check_encoded_choice;
pub use reply::{json_reply, model_failed};

/// One one-shot call of `model` on `prompt` under `env`, its text answer; a failure is a [`model_failed`] carrying
/// why. Tests pass a fake.
pub trait OneShot: Send + Sync + std::fmt::Debug {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String>;

    /// Run a previously checked selector and verify its routed ID when the transport reports it.
    /// The default delegates to sources without routing metadata, including test doubles.
    fn complete_resolved<'a>(
        &'a self,
        selector: &'a str,
        _exact_model: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String> {
        self.complete(selector, prompt, timeout, env)
    }
}

/// Check the picker pair before an inference route consumes its selector.
pub(crate) async fn complete_stored(
    one_shot: &dyn OneShot,
    selector: &str,
    choice: Option<&SessionModel>,
    prompt: &str,
    timeout: Duration,
    env: &Env,
) -> Result<String, Error> {
    if let Some(choice) = choice {
        if choice.model.starts_with("mimic/") {
            let picker = crate::catalog::load_bare_picker_catalog(env)
                .await
                .map_err(|e| Error::refused(e.to_string()))?;
            crate::swarm::models::check_choice_in_picker(&picker, choice)?;
            if choice.thinking.is_some() && picker.contains_key(selector) {
                return Err(Error::refused(
                    "the saved selector also names a literal model in the print route",
                ));
            }
        } else {
            check_encoded_choice(env, choice).await?;
        }
        one_shot
            .complete_resolved(selector, &choice.model, prompt, timeout, env)
            .await
    } else {
        one_shot.complete(selector, prompt, timeout, env).await
    }
}

/// The whole system prompt of a one-shot call: the callers' prompts carry their own instructions.
const ONESHOT_SYSTEM: &str = "Answer exactly as the user's message asks, with nothing else.";

/// Runs a standalone inference in Overlord's contained OMP configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct Omp;

impl OneShot for Omp {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move {
            run_model(
                &RealExec::new(env.clone()),
                model,
                None,
                prompt,
                timeout,
                env,
            )
            .await
        })
    }

    fn complete_resolved<'a>(
        &'a self,
        selector: &'a str,
        exact_model: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move {
            run_model(
                &RealExec::new(env.clone()),
                selector,
                Some(exact_model),
                prompt,
                timeout,
                env,
            )
            .await
        })
    }
}

const OUTPUT_LIMIT: usize = 1024 * 1024;

async fn run_model(
    exec: &dyn Exec,
    model: &str,
    exact_model: Option<&str>,
    prompt: &str,
    timeout: Duration,
    env: &Env,
) -> Result<String, Error> {
    // Older manually entered settings can be unqualified OMP selectors; keep their CLI semantics.
    if model.starts_with("mimic/") || !model.contains('/') {
        return run_omp(exec, model, prompt, timeout, env).await;
    }
    let body = json!({"model": model, "input": prompt, "instructions": ONESHOT_SYSTEM});
    let answer = gateway::infer(
        exec,
        env,
        gateway::Route::Responses,
        &body,
        timeout,
        OUTPUT_LIMIT,
    )
    .await
    .and_then(|reply| reply.completed(model, exact_model))
    .map_err(|why| model_failed(format!("{model:?}: {why}")))?;
    let mut text = String::new();
    for content in answer
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
        .filter_map(|item| item.get("content").and_then(Value::as_array))
        .flatten()
    {
        match content.get("type").and_then(Value::as_str) {
            Some("output_text") => text.push_str(
                content
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            Some("refusal") => {
                return Err(model_failed(format!(
                    "{model:?}: OMP model refused to answer"
                )));
            }
            _ => {}
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(model_failed(format!(
            "{model:?}: OMP model answered no text"
        )));
    }
    if trimmed.len() == text.len() {
        Ok(text)
    } else {
        Ok(trimmed.to_owned())
    }
}

/// `omp`'s arguments for one run of `model`. Bare: no session, tool, skill, rule, context file, extension or LSP.
fn omp_args(model: &str) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--no-session",
        "--no-tools",
        "--no-skills",
        "--no-rules",
        "--no-context-files",
        "--no-extensions",
        "--no-lsp",
        "--system-prompt",
        ONESHOT_SYSTEM,
        "--model",
    ]
    .map(str::to_owned)
    .into();
    args.push(model.to_owned());
    args
}

async fn run_omp(
    exec: &dyn Exec,
    model: &str,
    prompt: &str,
    timeout: Duration,
    env: &Env,
) -> Result<String, Error> {
    let program = omp_program(env);
    let cwd = tempfile::Builder::new()
        .prefix("overlord-oneshot-")
        .tempdir_in(env.tmpdir())
        .map_err(|e| model_failed(format!("a temp dir for omp: {e}")))?;
    let Contained { env: vars, unset } = contained(env);
    let mimic = model.starts_with("mimic/");
    let reserve = if mimic {
        EXPLAIN_TIMEOUT.min(timeout / 4)
    } else {
        Duration::ZERO
    };
    let mut call = Call::new(std::iter::once(program.clone()).chain(omp_args(model)))
        .cwd(cwd.path())
        .stdin(prompt)
        .timeout(timeout.saturating_sub(reserve));
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    // The caller's `timeout` covers omp and the look at Mimic after a failure: omp gets all of it but what that look may
    // use (at most `EXPLAIN_TIMEOUT`, a quarter of a short budget).
    let started = tokio::time::Instant::now();
    let ran = exec.run_async(&call).await;
    if ran.program_missing() {
        return Err(model_failed(crate::omp::omp_not_found(&program)));
    }
    let failure = if ran.timed_out {
        format!("omp did not answer within {timeout:?}")
    } else if ran.code == 0 {
        let answer = ran.out.trim();
        if answer.is_empty() {
            return Err(model_failed("omp printed no answer".to_owned()));
        }
        return Ok(answer.to_owned());
    } else {
        failure_reason(&ran.err, ran.code)
    };
    let failure = if mimic {
        explain_failure(env, failure, timeout.saturating_sub(started.elapsed())).await
    } else {
        failure
    };
    Err(model_failed(failure))
}

/// Why a failed omp failed: the last non-empty line of what it wrote to stderr, else its exit code.
pub(crate) fn failure_reason(stderr: &str, code: i32) -> String {
    stderr
        .split(['\n', '\r'])
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map_or_else(|| format!("omp exited {code}"), str::to_owned)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::omp_args;

    #[test]
    fn a_one_shot_loads_nothing() {
        let bare = omp_args("m");
        for flag in [
            "-p",
            "--no-session",
            "--no-tools",
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-extensions",
            "--no-lsp",
        ] {
            assert!(bare.iter().any(|a| a == flag), "{flag}");
        }
        assert!(!bare.iter().any(|a| a == "--only-mcp" || a == "--config"));
        let system = bare.iter().position(|a| a == "--system-prompt").unwrap();
        assert_eq!(bare[system + 1], super::ONESHOT_SYSTEM);
        assert_eq!(
            bare[bare.len() - 2..],
            ["--model".to_owned(), "m".to_owned()]
        );
    }

    use std::sync::Mutex;

    use overlord_core::Env;
    use overlord_core::exec::{Call, CallEnv, Exec, Ran};

    use super::{run_model, run_omp};

    /// What one call saw of its world while it ran: its working directory.
    #[derive(Debug, Clone)]
    struct Seen {
        call: Call,
        cwd_was_dir: bool,
    }

    #[derive(Debug)]
    struct Omp {
        ran: Ran,
        seen: Mutex<Vec<Seen>>,
    }

    impl Omp {
        fn answering(ran: Ran) -> Omp {
            Omp {
                ran,
                seen: Mutex::default(),
            }
        }

        fn only(&self) -> Seen {
            let seen = self.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            seen[0].clone()
        }
    }

    impl Exec for Omp {
        fn run(&self, call: &Call) -> Ran {
            self.seen.lock().unwrap().push(Seen {
                call: call.clone(),
                cwd_was_dir: call.cwd.as_ref().is_some_and(|d| d.is_dir()),
            });
            self.ran.clone()
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    fn env(dir: &std::path::Path) -> Env {
        Env::empty()
            .with("OVERLORD_OMP", "/opt/omp")
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
            .with("HOME", dir.join("home").to_string_lossy())
            .with("TMPDIR", dir.join("tmp").to_string_lossy())
    }

    fn world() -> (tempfile::TempDir, Env) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("tmp")).unwrap();
        let env = env(dir.path());
        (dir, env)
    }

    fn vars(call: &Call) -> &std::collections::BTreeMap<String, String> {
        let CallEnv::Add(vars) = &call.env;
        vars
    }

    #[tokio::test]
    async fn a_one_shot_runs_omp_bare_in_a_fresh_directory_with_the_prompt_on_stdin() {
        let (dir, env) = world();
        let exec = Omp::answering(Ran::ok("  A title \n"));
        let model = "mimic/claude-haiku-5-5:high";
        let answer = run_model(
            &exec,
            model,
            None,
            "name this",
            std::time::Duration::from_secs(60),
            &env,
        )
        .await;
        assert_eq!(answer.unwrap(), "A title");
        let seen = exec.only();
        let call = &seen.call;
        assert_eq!(call.argv[0], "/opt/omp");
        assert_eq!(call.argv[1..], omp_args(model));
        assert_eq!(call.stdin.as_deref(), Some(&b"name this"[..]));
        assert_eq!(call.timeout, std::time::Duration::from_secs(58));
        let cwd = call.cwd.clone().unwrap();
        assert!(seen.cwd_was_dir);
        assert_eq!(cwd.parent().unwrap(), dir.path().join("tmp"));
        assert!(
            cwd.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("overlord-oneshot-")
        );
        assert!(!cwd.exists(), "the directory goes with the run");
        let vars = vars(call);
        assert_eq!(
            vars["PI_CODING_AGENT_DIR"],
            dir.path().join("root/agent").to_string_lossy()
        );
        assert!(vars["OMP_DAEMON_DIR"].ends_with("/root/omp/root/run/daemon"));
        assert!(!vars.contains_key("OMP_MCP_STARTUP_TIMEOUT_MS"));
        for name in ["OMPCODE", "OMP_PROFILE", "PI_PROFILE", "OMP_DAEMON_TCP"] {
            assert!(call.unset.contains(&name.to_owned()), "{name}");
        }
    }

    #[tokio::test]
    async fn a_gateway_reply_from_the_base_model_is_not_a_literal_colon_model_reply() {
        let (_dir, env) = world();
        let base = "openai-codex/test-model";
        let selector = "openai-codex/test-model:high";
        let frame = serde_json::json!({"id": 1, "status": 200, "body": {
            "model": base,
            "status": "completed",
            "output": [{"type": "message", "content": [{"type": "output_text", "text": "a title"}]}]
        }});
        let exec =
            Omp::answering(Ran::default().with_raw(format!("{{\"ready\":true}}\n{frame}\n")));
        let timeout = std::time::Duration::from_secs(5);

        let err = run_model(&exec, selector, Some(selector), "name this", timeout, &env)
            .await
            .unwrap_err();
        assert!(err.message().contains("answered with a different model"));
        let answer = run_model(&exec, selector, Some(base), "name this", timeout, &env)
            .await
            .unwrap();
        assert_eq!(answer, "a title");
    }

    #[tokio::test]
    async fn a_short_budget_keeps_a_quarter_for_the_look_at_mimic() {
        let (_dir, env) = world();
        let exec = Omp::answering(Ran::ok("done"));
        let answer = run_omp(
            &exec,
            "mimic/m",
            "book it",
            std::time::Duration::from_secs(4),
            &env,
        )
        .await;
        assert_eq!(answer.unwrap(), "done");
        let seen = exec.only();
        assert_eq!(
            seen.call.timeout,
            std::time::Duration::from_secs(3),
            "a short budget keeps a quarter for the look at Mimic"
        );
    }

    #[tokio::test]
    async fn what_omp_does_wrong_is_a_model_failure_saying_why() {
        let (_dir, env) = world();
        let timeout = std::time::Duration::from_secs(5);
        let failure = |ran: Ran| {
            let env = env.clone();
            async move {
                let exec = Omp::answering(ran);
                let e = run_omp(&exec, "m", "p", timeout, &env).await.unwrap_err();
                (e.message().to_owned(), e.exit_code())
            }
        };
        let missing = Ran::code(127).with_err("ENOENT: no such file or directory");
        let (said, code) = failure(missing).await;
        assert_eq!(said, crate::omp::omp_not_found("/opt/omp"));
        assert_eq!(code, 2);
        let slow = Ran {
            code: 137,
            timed_out: true,
            ..Ran::default()
        };
        assert_eq!(failure(slow).await.0, "omp did not answer within 5s");
        assert_eq!(failure(Ran::ok(" \n")).await.0, "omp printed no answer");
        assert_eq!(
            failure(Ran::code(1).with_err("warming up\nboom: 402\n"))
                .await
                .0,
            "boom: 402"
        );
        assert_eq!(failure(Ran::code(3)).await.0, "omp exited 3");
    }

    #[tokio::test]
    async fn a_failure_with_a_silent_mimic_says_mimic_is_unreachable() {
        let fake = overlord_testkit::fake_anthropic::FakeAnthropic::start(
            &overlord_core::Env::for_tests(),
        );
        let dir = tempfile::tempdir().unwrap();
        let configured = fake.mimic_env(dir.path());
        let url = overlord_testkit::fake_anthropic::refused_origin(&configured);
        std::fs::write(
            dir.path().join("overlordd.json"),
            format!(r#"{{"OVERLORD_MIMIC_URL": "{url}"}}"#),
        )
        .unwrap();
        let env = configured
            .with("OVERLORD_OMP", "/opt/omp")
            .with("TMPDIR", dir.path().to_string_lossy());
        let timeout = std::time::Duration::from_secs(10);
        for ran in [
            Ran::code(1).with_err("503 upstream\n"),
            Ran {
                code: 137,
                timed_out: true,
                ..Ran::default()
            },
        ] {
            let exec = Omp::answering(ran);
            let e = run_omp(&exec, "mimic/m", "p", timeout, &env)
                .await
                .unwrap_err();
            assert!(
                e.message()
                    .starts_with(&format!("Mimic unreachable at {url}")),
                "{}",
                e.message()
            );
        }
        // A Mimic that answers leaves omp's own words.
        let env = fake.mimic_env(dir.path()).with("OVERLORD_OMP", "/opt/omp");
        let exec = Omp::answering(Ran::code(1).with_err("503 upstream\n"));
        let e = run_omp(&exec, "mimic/m", "p", timeout, &env)
            .await
            .unwrap_err();
        assert_eq!(e.message(), "503 upstream");
    }
}
