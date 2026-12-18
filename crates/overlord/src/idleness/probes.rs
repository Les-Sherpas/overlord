//! Running a close condition: a script that answers "is it done?" through overlordd's public API ([`run_condition`]),
//! on a read-scoped token, in a fresh empty directory, with a sterile environment, within
//! `idleness.probe-timeout-seconds`. It runs here, never on a node: it needs only the API.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::Duration;

use overlord_core::Env;
use overlord_node_proto::EXEC_TIMEOUT_MAX_S;
use rustix::process::{Signal, kill_process_group};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::bind::overlord_url;
use crate::idleness::cases::{Interpreter, interpreter_of};

/// The most output a run keeps.
const TAIL_BYTES: usize = 2048;

/// How a probe run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeRun {
    /// Exit 0: what it waited for holds. The output's tail.
    Held(String),
    /// Exit 1: not yet. The output's tail.
    NotYet(String),
    /// Exit 3: the condition names something that does not exist. The output's tail.
    Missing(String),
    /// Exit 4: it can no longer hold, so the holder must act. The output's tail.
    Failed(String),
    /// Any other exit, a timeout, a signal or a script that did not run. The output's tail, or why.
    Broken(String),
}

/// The last [`TAIL_BYTES`] of `text`, cut at a character boundary.
pub(crate) fn tail(text: &str) -> String {
    let text = text.trim_end();
    if text.len() <= TAIL_BYTES {
        return text.to_owned();
    }
    let mut from = text.len() - TAIL_BYTES;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text.get(from..).unwrap_or(text).to_owned()
}

/// What an exit code says: 0 held, 1 not yet, 3 missing, 4 failed, anything else (124 and 137 among them: a timeout) broken.
fn outcome(code: Option<i32>, timed_out: bool, output: &str) -> ProbeRun {
    let out = tail(output);
    match (code, timed_out) {
        (_, true) | (Some(124 | 137), false) => ProbeRun::Broken(format!("timed out: {out}")),
        (Some(0), false) => ProbeRun::Held(out),
        (Some(1), false) => ProbeRun::NotYet(out),
        (Some(3), false) => ProbeRun::Missing(out),
        (Some(4), false) => ProbeRun::Failed(out),
        (Some(code), false) => ProbeRun::Broken(format!("exit {code}: {out}")),
        (None, false) => ProbeRun::Broken(format!("killed by a signal: {out}")),
    }
}

/// The interpreter's argv: the script comes on stdin.
fn argv_of(interpreter: Interpreter) -> Vec<String> {
    let words: &[&str] = match interpreter {
        Interpreter::Bash => &["bash", "-s"],
        Interpreter::Sh => &["sh", "-s"],
        Interpreter::Python3 => &["python3", "-"],
        Interpreter::Bun => &["bun", "run", "-"],
    };
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The most of one stream a run keeps; the rest is read and dropped, so a chatty script never blocks on a full pipe.
const STREAM_KEEP: u64 = 1024 * 1024;

/// What `stream` says, as lossy text: its first [`STREAM_KEEP`] bytes, the rest read and dropped.
async fn drain(stream: Option<impl tokio::io::AsyncRead + Unpin>) -> String {
    let mut text = Vec::new();
    if let Some(stream) = stream {
        let mut kept = stream.take(STREAM_KEEP);
        // A read that fails ends the output there.
        let _ = kept.read_to_end(&mut text).await;
        let _ = tokio::io::copy(&mut kept.into_inner(), &mut tokio::io::sink()).await;
    }
    String::from_utf8_lossy(&text).into_owned()
}

/// What a condition run is given: the workspace, the read-scoped token, the argument per param, and when the card
/// was raised.
#[derive(Debug, Clone, Copy)]
pub struct ConditionCall<'a> {
    pub key: &'a str,
    pub token: &'a str,
    pub args: &'a BTreeMap<String, String>,
    /// The card's `raised_ts`, seconds since the epoch: `OVERLORD_SINCE` (whole seconds).
    pub since: f64,
    pub timeout_s: u32,
}

/// The SDK prelude a condition starts with, by its interpreter: `ovl_get`/`ovlGet` and friends over the public API.
const SDK_PYTHON: &str = include_str!("../../conditions/sdk.py");
const SDK_BUN: &str = include_str!("../../conditions/sdk.ts");
const SDK_SHELL: &str = include_str!("../../conditions/sdk.sh");

/// The environment variable that carries param `param`: `COND_` and the name upper-cased, `-` as `_`.
fn param_var(param: &str) -> String {
    let name: String = param
        .chars()
        .map(|c| {
            if c == '-' {
                '_'
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect();
    format!("COND_{name}")
}

/// How a script run through [`run_api_script`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptEnd {
    /// It exited (`code` none: killed by a signal), with what it wrote to each stream.
    Exited {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    /// It outlived its timeout, in seconds, and was killed with its process group.
    TimedOut(u32),
    /// It did not run, or its wait failed: why, with any output.
    Failed(String),
}

/// A script that reads overlordd's public API: its workspace, its read-scoped token, the variables it gets on top of
/// the common ones, and its time limit in seconds.
#[derive(Debug, Clone, Copy)]
pub struct ApiScriptCall<'a> {
    pub key: &'a str,
    pub token: &'a str,
    pub vars: &'a [(String, String)],
    pub timeout_s: u32,
}

/// Run `script` against overlordd's public API: on its shebang's interpreter, in a fresh empty directory that is also
/// its `HOME`, with exactly `PATH`, `HOME`, `OVERLORD_URL`, `OVERLORD_TOKEN`, `OVERLORD_KEY` and `call.vars`. Every script gets its interpreter's SDK prelude first (shell is the discouraged fallback). The caller mints the token before and revokes it after. Close conditions
/// ([`run_condition`]) and lens refresh scripts (`crate::lenses`) both run here.
pub async fn run_api_script(env: &Env, script: &str, call: &ApiScriptCall<'_>) -> ScriptEnd {
    let interpreter = match interpreter_of(script) {
        Ok(i) => i,
        Err(e) => return ScriptEnd::Failed(e.message().to_owned()),
    };
    let dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(e) => return ScriptEnd::Failed(format!("cannot make a directory to run in: {e}")),
    };
    let Some(cwd) = dir.path().to_str().map(str::to_owned) else {
        return ScriptEnd::Failed("the run directory is not UTF-8".to_owned());
    };
    let mut vars = vec![
        (
            "PATH".to_owned(),
            env.get("PATH").unwrap_or("/usr/bin:/bin").to_owned(),
        ),
        ("HOME".to_owned(), cwd.clone()),
        ("OVERLORD_URL".to_owned(), overlord_url(env)),
        ("OVERLORD_TOKEN".to_owned(), call.token.to_owned()),
        ("OVERLORD_KEY".to_owned(), call.key.to_owned()),
    ];
    vars.extend(call.vars.iter().cloned());
    let timeout_s = call.timeout_s.clamp(1, EXEC_TIMEOUT_MAX_S);
    let sdk = match interpreter {
        Interpreter::Python3 => SDK_PYTHON,
        Interpreter::Bun => SDK_BUN,
        Interpreter::Bash | Interpreter::Sh => SDK_SHELL,
    };
    // The shebang stays the first line: Bun refuses one anywhere else.
    let (shebang, body) = script.split_once('\n').unwrap_or((script, ""));
    let text = format!("{shebang}\n{sdk}\n{body}");
    // `dir` lives to here: the directory is removed when the run is over.
    run_script(interpreter, &text, &cwd, &vars, timeout_s).await
}

/// Run a condition `script` ([`run_api_script`]) with `OVERLORD_SINCE` and one `COND_<PARAM>` per argument on top. Exit
/// 0 holds, 1 is not yet, 3 names nothing that exists, 4 can no longer hold, anything else is broken.
pub async fn run_condition(env: &Env, script: &str, call: &ConditionCall<'_>) -> ProbeRun {
    let mut vars = vec![(
        "OVERLORD_SINCE".to_owned(),
        format!("{:.0}", call.since.floor()),
    )];
    vars.extend(
        call.args
            .iter()
            .map(|(param, value)| (param_var(param), value.clone())),
    );
    let api = ApiScriptCall {
        key: call.key,
        token: call.token,
        vars: &vars,
        timeout_s: call.timeout_s,
    };
    match run_api_script(env, script, &api).await {
        ScriptEnd::Exited {
            code,
            stdout,
            stderr,
        } => outcome(code, false, &format!("{stdout}{stderr}")),
        ScriptEnd::TimedOut(s) => ProbeRun::Broken(format!("timed out after {s}s")),
        ScriptEnd::Failed(why) => ProbeRun::Broken(why),
    }
}

/// The script on `interpreter`'s stdin with exactly `vars` as its environment, in its own process group in `cwd`,
/// killed with its group at `timeout_s`.
async fn run_script(
    interpreter: Interpreter,
    script: &str,
    cwd: &str,
    vars: &[(String, String)],
    timeout_s: u32,
) -> ScriptEnd {
    let words = argv_of(interpreter);
    let Some((program, args)) = words.split_first() else {
        return ScriptEnd::Failed("no interpreter".to_owned());
    };
    let spawned = tokio::process::Command::new(program)
        .args(args)
        .env_clear()
        .envs(vars.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return ScriptEnd::Failed(format!("cannot run {program} in {cwd}: {e}")),
    };
    let pid = child.id();
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let feed = async move {
        if let Some(mut stdin) = stdin {
            // A script that exits before reading it all closes the pipe: its exit code is the answer.
            let _ = stdin.write_all(script.as_bytes()).await;
        }
    };
    let out = drain(stdout);
    let err = drain(stderr);
    let run = async {
        let ((), out, err, status) = tokio::join!(feed, out, err, child.wait());
        (out, err, status)
    };
    match tokio::time::timeout(Duration::from_secs(u64::from(timeout_s)), run).await {
        Ok((stdout, stderr, Ok(status))) => ScriptEnd::Exited {
            code: status.code(),
            stdout,
            stderr,
        },
        Ok((out, err, Err(e))) => {
            ScriptEnd::Failed(format!("{e}: {}", tail(&format!("{out}{err}"))))
        }
        Err(_) => {
            if let Some(group) = pid.and_then(crate::processes::host::pid_of) {
                // The group is gone already: nothing to kill.
                let _ = kill_process_group(group, Signal::KILL);
            }
            ScriptEnd::TimedOut(timeout_s)
        }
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

    #[test]
    fn exit_codes_are_held_not_yet_or_broken_and_the_tail_is_bounded() {
        assert_eq!(outcome(Some(0), false, "ok\n"), ProbeRun::Held("ok".into()));
        assert_eq!(
            outcome(Some(1), false, "later"),
            ProbeRun::NotYet("later".into())
        );
        assert!(
            matches!(outcome(Some(2), false, "x"), ProbeRun::Broken(m) if m.starts_with("exit 2"))
        );
        assert!(
            matches!(outcome(Some(124), false, "x"), ProbeRun::Broken(m) if m.starts_with("timed out"))
        );
        assert!(
            matches!(outcome(Some(137), false, "x"), ProbeRun::Broken(m) if m.starts_with("timed out"))
        );
        assert!(matches!(outcome(Some(0), true, "x"), ProbeRun::Broken(_)));
        assert!(matches!(outcome(None, false, "x"), ProbeRun::Broken(_)));
        let long = format!("{}end", "é".repeat(3000));
        let t = tail(&long);
        assert!(t.len() <= TAIL_BYTES && t.ends_with("end"));
    }

    fn call(args: &BTreeMap<String, String>, timeout_s: u32) -> ConditionCall<'_> {
        ConditionCall {
            key: "acme",
            token: "ovl_c_secret",
            args,
            since: 1234.9,
            timeout_s,
        }
    }

    #[test]
    fn exit_three_and_four_are_missing_and_failed() {
        assert_eq!(
            outcome(Some(3), false, "no such pr"),
            ProbeRun::Missing("no such pr".into())
        );
        assert_eq!(
            outcome(Some(4), false, "closed"),
            ProbeRun::Failed("closed".into())
        );
    }

    #[tokio::test]
    async fn a_condition_sees_exactly_the_contract_environment() {
        let args = BTreeMap::from([
            ("pr".to_owned(), "https://x/1".to_owned()),
            ("min-version".to_owned(), "1.2".to_owned()),
        ]);
        // overlordd's own environment (cargo sets CARGO_PKG_NAME for every test) and the session's identity never
        // reach a condition; only the listed variables do.
        let env = Env::for_tests()
            .with("OVERLORD_SESSION", "Ann")
            .with("OVERLORD_URL", "http://127.0.0.1:9/");
        let script = "#!/bin/sh\nenv | cut -d= -f1 | grep -E '^(PATH|HOME|OVERLORD_.*|COND_.*|CARGO_PKG_NAME|GIT_.*)$' | sort | tr '\\n' ' '\necho\necho \"$OVERLORD_URL $OVERLORD_TOKEN $OVERLORD_KEY $OVERLORD_SINCE $COND_PR $COND_MIN_VERSION [$OVERLORD_SESSION]\"\npwd\necho \"$HOME\"";
        let ran = run_condition(&env, script, &call(&args, 10)).await;
        let ProbeRun::Held(out) = ran else {
            panic!("{ran:?}")
        };
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[0],
            "COND_MIN_VERSION COND_PR HOME OVERLORD_KEY OVERLORD_SINCE OVERLORD_TOKEN OVERLORD_URL PATH "
        );
        assert_eq!(
            lines[1],
            "http://127.0.0.1:9 ovl_c_secret acme 1234 https://x/1 1.2 []"
        );
        assert_eq!(lines[2], lines[3], "HOME is the working directory");
    }

    #[tokio::test]
    async fn the_run_directory_is_fresh_and_removed_afterwards() {
        let args = BTreeMap::new();
        let env = Env::for_tests();
        let script = "#!/bin/sh\nls -A | wc -l\ntouch left-behind\npwd";
        let first = run_condition(&env, script, &call(&args, 10)).await;
        let second = run_condition(&env, script, &call(&args, 10)).await;
        let (ProbeRun::Held(a), ProbeRun::Held(b)) = (first, second) else {
            panic!("both hold")
        };
        let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        assert_eq!((a[0].trim(), b[0].trim()), ("0", "0"));
        assert!(!std::path::Path::new(a[1]).exists());
    }

    #[tokio::test]
    async fn a_condition_that_outlives_its_timeout_is_broken_and_killed() {
        let args = BTreeMap::new();
        let started = std::time::Instant::now();
        let ran = run_condition(&Env::for_tests(), "#!/bin/sh\nsleep 30", &call(&args, 1)).await;
        assert!(
            matches!(&ran, ProbeRun::Broken(m) if m.contains("timed out")),
            "{ran:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn exit_codes_of_a_condition_map_and_exit_two_is_broken() {
        let args = BTreeMap::new();
        let env = Env::for_tests();
        for (script, want) in [
            ("#!/bin/sh\necho yes", "held"),
            ("#!/bin/bash\necho later\nexit 1", "not-yet"),
            ("#!/bin/sh\necho gone\nexit 3", "missing"),
            ("#!/bin/sh\necho over\nexit 4", "failed"),
            ("#!/bin/sh\necho boom >&2\nexit 2", "broken"),
            ("#!/bin/sh\nexit 7", "broken"),
        ] {
            let ran = run_condition(&env, script, &call(&args, 10)).await;
            let got = match &ran {
                ProbeRun::Held(_) => "held",
                ProbeRun::NotYet(_) => "not-yet",
                ProbeRun::Missing(_) => "missing",
                ProbeRun::Failed(_) => "failed",
                ProbeRun::Broken(_) => "broken",
            };
            assert_eq!(got, want, "{script}: {ran:?}");
        }
    }

    #[tokio::test]
    async fn the_sdk_is_defined_for_python_bun_and_shell_and_a_foreign_shebang_is_broken() {
        let args = BTreeMap::from([("pr".to_owned(), "x".to_owned())]);
        let env = Env::for_tests();
        let ran = run_condition(
            &env,
            "#!/usr/bin/env python3\nprint(int(ovl_since()), ovl_arg('pr'))",
            &call(&args, 10),
        )
        .await;
        assert_eq!(ran, ProbeRun::Held("1234 x".into()));
        let ran = run_condition(
            &env,
            "#!/usr/bin/env bun\nconsole.log(Math.floor(ovlSince()), ovlArg(\"pr\"));",
            &call(&args, 10),
        )
        .await;
        assert_eq!(ran, ProbeRun::Held("1234 x".into()));
        let ran = run_condition(&env, "#!/bin/bash\novl_since", &call(&args, 10)).await;
        assert_eq!(ran, ProbeRun::Held("1234".into()));
        let ran = run_condition(&env, "#!/usr/bin/env node\n1", &call(&args, 10)).await;
        assert!(matches!(ran, ProbeRun::Broken(_)));
    }
}
