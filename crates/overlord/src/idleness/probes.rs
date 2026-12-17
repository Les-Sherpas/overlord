//! Running a `wait-<name>` probe (spec "Probe contract"): the script on the interpreter's stdin, in the ticket's
//! worktree, within `idleness.probe-timeout-seconds`. A node-placed session's probe runs on its node ([`NodeExec`]); a
//! central session's runs here, as overlordd's user, which is the user its sessions run as. Its environment is the one
//! the session host composes sessions from ([`Swarm::env`]): `HOME`, `PATH` and the `gh` account selection.
//! Slice W of docs/plans/2026-12-17-agent-idleness.md owns this file.

use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use overlord_node_proto::{EXEC_TIMEOUT_MAX_S, ExecBody, ExecResultBody};
use rustix::process::{Signal, kill_process_group};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::idleness::cases::{Interpreter, interpreter_of};
use crate::node::link::Links;
use crate::rpc::backend::BoxFuture;
use crate::store::blockers::ProbeRow;
use crate::store::sessions::node_of_pane;
use crate::store::tickets::record_of;
use crate::swarm::Swarm;

/// The most output a run keeps.
const TAIL_BYTES: usize = 2048;

/// How a probe run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeRun {
    /// Exit 0: what it waited for holds. The output's tail.
    Held(String),
    /// Exit 1: not yet. The output's tail.
    NotYet(String),
    /// Any other exit, a timeout, a signal or a script that did not run. The output's tail, or why.
    Broken(String),
}

/// Where a node-placed session's probe runs: the node's direct command ([`Links::exec`]).
pub trait NodeExec: Send + Sync {
    fn exec<'a>(&'a self, node: &'a str, body: ExecBody) -> BoxFuture<'a, ExecResultBody>;
}

impl NodeExec for Links {
    fn exec<'a>(&'a self, node: &'a str, body: ExecBody) -> BoxFuture<'a, ExecResultBody> {
        Box::pin(Links::exec(self, node, body))
    }
}

/// The last [`TAIL_BYTES`] of `text`, cut at a character boundary.
fn tail(text: &str) -> String {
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

/// What an exit code says: 0 held, 1 not yet, anything else (124 and 137 among them: a timeout) broken.
fn outcome(code: Option<i32>, timed_out: bool, output: &str) -> ProbeRun {
    let out = tail(output);
    match (code, timed_out) {
        (_, true) | (Some(124 | 137), false) => ProbeRun::Broken(format!("timed out: {out}")),
        (Some(0), false) => ProbeRun::Held(out),
        (Some(1), false) => ProbeRun::NotYet(out),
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

/// Everything `stream` says, as lossy text.
async fn drain(stream: Option<impl tokio::io::AsyncRead + Unpin>) -> String {
    let mut text = Vec::new();
    if let Some(mut stream) = stream {
        // A read that fails ends the output there.
        let _ = stream.read_to_end(&mut text).await;
    }
    String::from_utf8_lossy(&text).into_owned()
}

static REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Run `probe` for ticket `slug`: on its session's node, else here.
pub async fn run_probe(
    s: &Swarm,
    nodes: &dyn NodeExec,
    key: &str,
    slug: &str,
    probe: &ProbeRow,
    timeout_s: u32,
) -> ProbeRun {
    let interpreter = match interpreter_of(&probe.script) {
        Ok(i) => i,
        Err(e) => return ProbeRun::Broken(e.message().to_owned()),
    };
    let (worktree, node) = {
        let db = s.db();
        let record = match record_of(&db, key, slug) {
            Ok(r) => r,
            Err(e) => return ProbeRun::Broken(e.message().to_owned()),
        };
        let node = match record
            .session
            .as_deref()
            .map(|name| node_of_pane(&db, name))
        {
            Some(Ok(node)) => node,
            Some(Err(e)) => return ProbeRun::Broken(e.message().to_owned()),
            None => None,
        };
        (record.worktree, node)
    };
    let Some(cwd) = worktree else {
        return ProbeRun::Broken(format!("{slug} has no worktree to run the probe in"));
    };
    let timeout_s = timeout_s.clamp(1, EXEC_TIMEOUT_MAX_S);
    match node {
        Some(node) => {
            let body = ExecBody {
                request: format!(
                    "probe-{}-{}",
                    s.now().to_bits(),
                    REQUESTS.fetch_add(1, Ordering::Relaxed)
                ),
                argv: argv_of(interpreter),
                cwd: Some(cwd),
                timeout_s,
                stdin: Some(probe.script.clone()),
            };
            match nodes.exec(&node, body).await {
                Ok(done) => outcome(
                    done.exit_code,
                    done.timed_out,
                    &format!("{}{}", done.stdout, done.stderr),
                ),
                Err(e) => ProbeRun::Broken(e.message().to_owned()),
            }
        }
        None => run_here(s, interpreter, &probe.script, &cwd, timeout_s).await,
    }
}

/// The script on `interpreter`'s stdin, in its own process group in `cwd`, killed with its group at `timeout_s`.
async fn run_here(
    s: &Swarm,
    interpreter: Interpreter,
    script: &str,
    cwd: &str,
    timeout_s: u32,
) -> ProbeRun {
    let words = argv_of(interpreter);
    let Some((program, args)) = words.split_first() else {
        return ProbeRun::Broken("no interpreter".to_owned());
    };
    let spawned = tokio::process::Command::new(program)
        .args(args)
        .env_clear()
        .envs(s.env.vars())
        .current_dir(cwd)
        .process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return ProbeRun::Broken(format!("cannot run {program} in {cwd}: {e}")),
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
        (format!("{out}{err}"), status)
    };
    match tokio::time::timeout(Duration::from_secs(u64::from(timeout_s)), run).await {
        Ok((output, Ok(status))) => outcome(status.code(), false, &output),
        Ok((output, Err(e))) => ProbeRun::Broken(format!("{e}: {}", tail(&output))),
        Err(_) => {
            if let Some(group) = pid.and_then(crate::processes::host::pid_of) {
                // The group is gone already: nothing to kill.
                let _ = kill_process_group(group, Signal::KILL);
            }
            ProbeRun::Broken(format!("timed out after {timeout_s}s"))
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
    use crate::idleness::engine::fixture::{Fixture, KEY};

    struct NoNodes;
    impl NodeExec for NoNodes {
        fn exec<'a>(&'a self, _: &'a str, _: ExecBody) -> BoxFuture<'a, ExecResultBody> {
            Box::pin(async { panic!("a central session's probe runs here") })
        }
    }

    fn row(script: &str) -> ProbeRow {
        ProbeRow {
            name: "x-done".to_owned(),
            description: "d".to_owned(),
            script: script.to_owned(),
            created_by: "Ann".to_owned(),
        }
    }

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

    #[tokio::test]
    async fn a_script_runs_in_the_worktree_and_its_exit_code_is_the_answer() {
        let w = Fixture::new();
        for (script, want) in [
            ("#!/bin/bash\npwd\nexit 0", "held"),
            ("#!/bin/bash\necho not yet\nexit 1", "not-yet"),
            ("#!/bin/bash\necho boom >&2\nexit 2", "broken"),
        ] {
            let ran = run_probe(&w.swarm, &NoNodes, KEY, "a", &row(script), 10).await;
            let got = match &ran {
                ProbeRun::Held(_) => "held",
                ProbeRun::NotYet(_) => "not-yet",
                ProbeRun::Broken(_) => "broken",
            };
            assert_eq!(got, want, "{ran:?}");
        }
        let ran = run_probe(&w.swarm, &NoNodes, KEY, "a", &row("#!/bin/bash\npwd"), 10).await;
        let ProbeRun::Held(out) = ran else {
            panic!("{ran:?}")
        };
        assert!(
            std::fs::canonicalize(&w.worktree)
                .unwrap()
                .ends_with(out.rsplit('/').next().unwrap()),
            "{out}"
        );
    }

    #[tokio::test]
    async fn a_script_past_its_timeout_is_broken_and_killed() {
        let w = Fixture::new();
        let started = std::time::Instant::now();
        let ran = run_probe(
            &w.swarm,
            &NoNodes,
            KEY,
            "a",
            &row("#!/bin/bash\nsleep 30"),
            1,
        )
        .await;
        assert!(
            matches!(&ran, ProbeRun::Broken(m) if m.contains("timed out")),
            "{ran:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn a_script_with_a_foreign_shebang_is_broken_before_it_runs() {
        let w = Fixture::new();
        let ran = run_probe(
            &w.swarm,
            &NoNodes,
            KEY,
            "a",
            &row("#!/usr/bin/env node\n1"),
            5,
        )
        .await;
        assert!(matches!(ran, ProbeRun::Broken(_)));
    }
}
