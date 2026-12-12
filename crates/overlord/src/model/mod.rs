//! One-shot model calls (titles, scout scans, reply drafts, footprint): one prompt, one text answer, no tool and no
//! session. [`OneShot`] is the seam the callers hold; [`Omp`] runs `omp -p` contained, no tool and no session, and
//! [`OmpMcp`] runs it with one MCP server's tools, for a calendar order; their models are Mimic's (the generated
//! `models.yml`); a failure or a timeout with Mimic configured and silent says `Mimic unreachable at <url>`, the look at
//! Mimic taking part of the caller's `timeout`, never more. [`reply`] parses what came back.

pub mod reply;
pub mod thinking;

use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error, RealExec};

use crate::mimic::gateway::{EXPLAIN_TIMEOUT, explain_failure};
use crate::omp::{Contained, contained, omp_program};
use crate::rpc::BoxFuture;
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
}

/// The whole system prompt of a one-shot call: the callers' prompts carry their own instructions.
const ONESHOT_SYSTEM: &str = "Answer exactly as the user's message asks, with nothing else.";

/// `omp -p` on the prompt, contained (`omp::contained`) and bare: no session, tool, skill, rule, context file,
/// extension or LSP, run in a fresh temp dir so omp's project discovery finds nothing. Its failure is a
/// [`model_failed`] carrying omp's last stderr line.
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
            run_omp(
                &RealExec::new(env.clone()),
                model,
                Tools::None,
                prompt,
                timeout,
                env,
            )
            .await
        })
    }
}

/// What a run may call: nothing (a one-shot), or one MCP server's tools and nothing else (a calendar order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tools<'a> {
    None,
    McpOnly(&'a str),
}

/// The system prompt of an MCP run: the user's message carries the steps and the answer's shape.
const MCP_SYSTEM: &str = "Carry out exactly the steps the user's message gives with the tools you have, then answer exactly as it asks, with nothing else.";

/// The config overlay an MCP run reads (`--config`): MCP tools stay top-level tools, never bash commands, the servers
/// run in this process, not through omp's shared daemon (as the sessions' own overlay, `omp::OVERLAY`, says), and
/// omp's auto-QA `report_issue` tool is not added to the run's tools.
const MCP_OVERLAY: &str =
    "tools:\n  commands: false\nmcp:\n  shared: false\ndev:\n  autoqa: false\n";

/// `omp`'s arguments for one run of `model`. Bare: no session, tool, skill, rule, context file, extension or LSP.
/// `McpOnly(server)`: the same, but `--only-mcp <server>` in place of `--no-tools` (which would load no MCP at all),
/// and `overlay` (the path of an `MCP_OVERLAY` file). Settled against omp 19.4.4 by a real `omp` run reading the tools
/// of its request:
/// - `--only-mcp` alone leaves every built-in tool (`read`, `bash`, `edit`, …) in the request beside the server's;
/// - `--tools` filters built-ins only: an MCP tool is never dropped by it, and a name omp does not know (`none`) is
///   refused, so MCP tool names are not listed. `--tools=` (empty) enables no built-in;
/// - the MCP tools are request tools (not bash commands) and only `--only-mcp`'s server's, 300 of the fake's 300;
/// - the `report_issue` tool joins the request unless `dev.autoqa` is off, which `MCP_OVERLAY` does.
pub fn omp_args(model: &str, tools: Tools<'_>, overlay: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = vec!["-p".into(), "--no-session".into()];
    match tools {
        Tools::None => args.push("--no-tools".into()),
        Tools::McpOnly(server) => {
            args.extend(["--only-mcp".into(), server.to_owned(), "--tools=".into()]);
            if let Some(overlay) = overlay {
                args.extend(["--config".into(), overlay.to_owned()]);
            }
        }
    }
    args.extend(
        [
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-extensions",
            "--no-lsp",
            "--system-prompt",
        ]
        .map(str::to_owned),
    );
    args.push(match tools {
        Tools::None => ONESHOT_SYSTEM.to_owned(),
        Tools::McpOnly(_) => MCP_SYSTEM.to_owned(),
    });
    args.extend(["--model".into(), model.to_owned()]);
    args
}

/// One headless run of `model` on `prompt` that may call the MCP server `server`'s tools and nothing else; its text
/// answer, or a [`model_failed`]. Tests pass a fake.
pub trait McpRun: Send + Sync + std::fmt::Debug {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        server: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String>;
}

/// [`McpRun`] through `omp -p`, contained as [`Omp`] is.
#[derive(Debug, Clone, Copy, Default)]
pub struct OmpMcp;

impl McpRun for OmpMcp {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        server: &'a str,
        prompt: &'a str,
        timeout: Duration,
        env: &'a Env,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move {
            run_omp(
                &RealExec::new(env.clone()),
                model,
                Tools::McpOnly(server),
                prompt,
                timeout,
                env,
            )
            .await
        })
    }
}

async fn run_omp(
    exec: &dyn Exec,
    model: &str,
    tools: Tools<'_>,
    prompt: &str,
    timeout: Duration,
    env: &Env,
) -> Result<String, Error> {
    let program = omp_program(env);
    let cwd = tempfile::Builder::new()
        .prefix("overlord-oneshot-")
        .tempdir_in(env.tmpdir())
        .map_err(|e| model_failed(format!("a temp dir for omp: {e}")))?;
    let overlay = match tools {
        Tools::None => None,
        Tools::McpOnly(_) => {
            let path = cwd.path().join("overlay.yml");
            std::fs::write(&path, MCP_OVERLAY)
                .map_err(|e| model_failed(format!("an overlay for omp: {e}")))?;
            Some(path.to_string_lossy().into_owned())
        }
    };
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new(std::iter::once(program.clone()).chain(omp_args(
        model,
        tools,
        overlay.as_deref(),
    )))
    .cwd(cwd.path())
    .stdin(prompt)
    .timeout(timeout.saturating_sub(EXPLAIN_TIMEOUT.min(timeout / 4)));
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    if matches!(tools, Tools::McpOnly(_)) {
        // The first turn must see the server's tools: omp's default MCP discovery window is 250 ms.
        call = call.env_add("OMP_MCP_STARTUP_TIMEOUT_MS", "0");
    }
    // The caller's `timeout` covers omp and the look at Mimic after a failure: omp gets all of it but what that look may
    // use (at most `EXPLAIN_TIMEOUT`, a quarter of a short budget).
    let started = tokio::time::Instant::now();
    let ran = exec.run_async(&call).await;
    if ran.program_missing() {
        return Err(model_failed(crate::omp::omp_not_found(&program)));
    }
    if ran.timed_out {
        // A Mimic whose connections hang keeps omp silent until here: say so.
        return Err(model_failed(
            explain_failure(
                env,
                format!("omp did not answer within {timeout:?}"),
                timeout.saturating_sub(started.elapsed()),
            )
            .await,
        ));
    }
    if ran.code == 0 {
        let answer = ran.out.trim().to_owned();
        if answer.is_empty() {
            return Err(model_failed("omp printed no answer".to_owned()));
        }
        return Ok(answer);
    }
    Err(model_failed(
        explain_failure(
            env,
            failure_reason(&ran.err, ran.code),
            timeout.saturating_sub(started.elapsed()),
        )
        .await,
    ))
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

    use super::{Tools, failure_reason, omp_args};

    #[test]
    fn a_failed_omp_is_the_last_line_it_said_else_how_it_exited() {
        assert_eq!(
            failure_reason("warming up\r\nboom: 402\r\n\n  \n", 1),
            "boom: 402"
        );
        assert_eq!(failure_reason(" \n\r\n", 3), "omp exited 3");
        assert_eq!(failure_reason("", 137), "omp exited 137");
    }

    #[test]
    fn a_one_shot_loads_nothing_and_an_mcp_run_loads_only_its_server() {
        let bare = omp_args("m", Tools::None, None);
        assert!(bare.contains(&"--no-tools".to_owned()));
        assert!(!bare.iter().any(|a| a == "--only-mcp"));
        let mcp = omp_args(
            "m",
            Tools::McpOnly("google-calendar"),
            Some("/t/overlay.yml"),
        );
        let at = mcp.iter().position(|a| a == "--only-mcp").unwrap();
        assert_eq!(mcp[at + 1], "google-calendar");
        assert!(
            !mcp.iter().any(|a| a == "--no-tools"),
            "--no-tools would load no MCP"
        );
        assert!(
            mcp.iter().any(|a| a == "--tools="),
            "no built-in tool beside the server's"
        );
        for flag in [
            "-p",
            "--no-session",
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-extensions",
            "--no-lsp",
        ] {
            assert!(mcp.iter().any(|a| a == flag), "{flag}");
        }
        let config = mcp.iter().position(|a| a == "--config").unwrap();
        assert_eq!(mcp[config + 1], "/t/overlay.yml");
        assert_eq!(mcp[mcp.len() - 2..], ["--model".to_owned(), "m".to_owned()]);
    }

    use std::sync::Mutex;

    use overlord_core::Env;
    use overlord_core::exec::{Call, CallEnv, Exec, Ran};

    use super::{MCP_OVERLAY, run_omp};

    /// What one call saw of its world while it ran: its working directory and, for an MCP run, the overlay file.
    #[derive(Debug, Clone)]
    struct Seen {
        call: Call,
        cwd_was_dir: bool,
        overlay: Option<String>,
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
            let overlay = call
                .argv
                .iter()
                .position(|a| a == "--config")
                .and_then(|at| std::fs::read_to_string(&call.argv[at + 1]).ok());
            self.seen.lock().unwrap().push(Seen {
                call: call.clone(),
                cwd_was_dir: call.cwd.as_ref().is_some_and(|d| d.is_dir()),
                overlay,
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
        let answer = run_omp(
            &exec,
            "claude-haiku-5-5",
            Tools::None,
            "name this",
            std::time::Duration::from_secs(60),
            &env,
        )
        .await;
        assert_eq!(answer.unwrap(), "A title");
        let seen = exec.only();
        let call = &seen.call;
        assert_eq!(call.argv[0], "/opt/omp");
        assert_eq!(
            call.argv[1..],
            omp_args("claude-haiku-5-5", Tools::None, None)
        );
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
        assert_eq!(seen.overlay, None);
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
    async fn an_mcp_run_gets_its_overlay_its_server_and_no_discovery_window() {
        let (_dir, env) = world();
        let exec = Omp::answering(Ran::ok("done"));
        let answer = run_omp(
            &exec,
            "m",
            Tools::McpOnly("google-calendar"),
            "book it",
            std::time::Duration::from_secs(4),
            &env,
        )
        .await;
        assert_eq!(answer.unwrap(), "done");
        let seen = exec.only();
        assert_eq!(seen.overlay.as_deref(), Some(MCP_OVERLAY));
        let at = seen
            .call
            .argv
            .iter()
            .position(|a| a == "--only-mcp")
            .unwrap();
        assert_eq!(seen.call.argv[at + 1], "google-calendar");
        assert_eq!(vars(&seen.call)["OMP_MCP_STARTUP_TIMEOUT_MS"], "0");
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
                let e = run_omp(&exec, "m", Tools::None, "p", timeout, &env)
                    .await
                    .unwrap_err();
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
            let e = run_omp(&exec, "m", Tools::None, "p", timeout, &env)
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
        let e = run_omp(&exec, "m", Tools::None, "p", timeout, &env)
            .await
            .unwrap_err();
        assert_eq!(e.message(), "503 upstream");
    }
}
