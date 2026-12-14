#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! `node exec`: the node's run of one command (exit code, streams, stdin, cwd, timeout, output cap) on this machine's
//! `/bin/sh`, and the round trip from the central's [`Links::exec`] to an in-process fake node and back.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_db::testdb;
use overlord_node_proto::{EXEC_OUTPUT_MAX_BYTES, ExecBody, ExecResultBody, NodeId};

use super::{Execs, NodeExecs, exec_problem, run};
use crate::node::link::Links;
use crate::rpc::remote::fake_node::{FakeCaps, link_fake_node, link_fake_node_on};

const LAPTOP: &str = "laptop-work-fpwffdbk";

fn sh(cmd: &str) -> ExecBody {
    ExecBody {
        request: "r1".to_owned(),
        argv: vec!["/bin/sh".to_owned(), "-c".to_owned(), cmd.to_owned()],
        cwd: None,
        timeout_s: 10,
        stdin: None,
    }
}

fn env() -> Env {
    Env::for_tests()
}

async fn run_here(exec: &ExecBody) -> ExecResultBody {
    let home = tempfile::tempdir().unwrap();
    run(exec, &env(), home.path()).await
}

#[tokio::test]
async fn a_command_answers_its_exit_code_its_streams_and_reads_its_stdin() {
    let mut exec = sh("read line; echo \"got $line\"; echo oops >&2; exit 3");
    exec.stdin = Some("hello\n".to_owned());
    let result = run_here(&exec).await;
    assert_eq!(result.request, "r1");
    assert_eq!(result.exit_code, Some(3));
    assert_eq!(result.signal, None);
    assert!(!result.timed_out);
    assert_eq!(result.stdout, "got hello\n");
    assert_eq!(result.stderr, "oops\n");
    assert!(!result.stdout_truncated && !result.stderr_truncated);
    assert_eq!(result.not_run, None);
}

#[tokio::test]
async fn a_command_runs_in_its_cwd_else_in_the_home_and_never_sees_sudo_askpass() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let env = env().with("SUDO_ASKPASS", "/tmp/askpass");
    let probe = "pwd -P; echo \"askpass=${SUDO_ASKPASS-unset}\"";
    let in_home = run(&sh(probe), &env, home.path()).await;
    let canonical = |p: &std::path::Path| p.canonicalize().unwrap().display().to_string();
    assert_eq!(
        in_home.stdout,
        format!("{}\naskpass=unset\n", canonical(home.path()))
    );
    let mut exec = sh(probe);
    exec.cwd = Some(elsewhere.path().display().to_string());
    let in_cwd = run(&exec, &env, home.path()).await;
    assert_eq!(
        in_cwd.stdout,
        format!("{}\naskpass=unset\n", canonical(elsewhere.path()))
    );
}

#[tokio::test]
async fn a_timeout_stops_the_whole_process_group_and_says_so() {
    let mut exec = sh("sleep 30 & sleep 30");
    exec.timeout_s = 1;
    let started = Instant::now();
    let result = run_here(&exec).await;
    assert!(result.timed_out, "{result:?}");
    assert_eq!(result.exit_code, None);
    assert_eq!(result.signal, Some(15), "SIGTERM ended it: {result:?}");
    // The background `sleep` held the pipes: had it survived, the run would have waited on them.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn each_stream_keeps_its_first_256_kib_and_flags_the_rest() {
    let size = EXEC_OUTPUT_MAX_BYTES + 1000;
    let result = run_here(&sh(&format!(
        "head -c {size} /dev/zero | tr '\\0' a; head -c 10 /dev/zero | tr '\\0' b >&2"
    )))
    .await;
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.stdout.len(), EXEC_OUTPUT_MAX_BYTES);
    assert!(result.stdout.bytes().all(|b| b == b'a'));
    assert!(result.stdout_truncated);
    assert_eq!(result.stderr, "bbbbbbbbbb");
    assert!(!result.stderr_truncated);
}

#[tokio::test]
async fn what_cannot_run_is_answered_not_run_with_why() {
    let mut exec = sh("true");
    exec.cwd = Some("/nonexistent/dir".to_owned());
    let result = run_here(&exec).await;
    assert_eq!((result.exit_code, result.signal), (None, None));
    assert!(
        result
            .not_run
            .as_deref()
            .unwrap()
            .contains("/nonexistent/dir is not a directory"),
        "{result:?}"
    );

    let missing = ExecBody {
        argv: vec!["/nonexistent/program".to_owned()],
        ..sh("")
    };
    let result = run_here(&missing).await;
    assert!(
        result.not_run.as_deref().unwrap().contains("did not start"),
        "{result:?}"
    );
}

#[test]
fn a_command_that_cannot_travel_is_named_before_it_is_sent() {
    let empty = ExecBody {
        argv: Vec::new(),
        ..sh("")
    };
    assert!(exec_problem(&empty).unwrap().contains("an empty command"));
    let relative = ExecBody {
        cwd: Some("code/app".to_owned()),
        ..sh("true")
    };
    assert!(
        exec_problem(&relative)
            .unwrap()
            .contains("not an absolute path")
    );
    for timeout_s in [0, 601] {
        let exec = ExecBody {
            timeout_s,
            ..sh("true")
        };
        assert!(
            exec_problem(&exec).unwrap().contains("1 to 600 s"),
            "{timeout_s}"
        );
    }
    let nul = sh("echo \0");
    assert!(exec_problem(&nul).unwrap().contains("NUL"));
    assert_eq!(exec_problem(&sh("true")), None);
}

#[tokio::test]
async fn a_node_runs_at_most_its_limit_of_commands_at_once() {
    let execs = Arc::new(NodeExecs::new(env()));
    let mut slow = sh("sleep 2");
    slow.timeout_s = 5;
    let running: Vec<_> = (0..super::EXECS_MAX)
        .map(|_| {
            let (execs, slow) = (Arc::clone(&execs), slow.clone());
            tokio::spawn(async move { execs.answer(&slow).await })
        })
        .collect();
    crate::rpc::remote::fake_node::until(|| {
        execs.running.load(std::sync::atomic::Ordering::SeqCst) == super::EXECS_MAX
    })
    .await;
    let refused = execs.answer(&sh("true")).await;
    assert!(
        refused.not_run.as_deref().unwrap().contains("already run"),
        "{refused:?}"
    );
    for run in running {
        assert_eq!(run.await.unwrap().exit_code, Some(0));
    }
    assert_eq!(execs.answer(&sh("true")).await.exit_code, Some(0));
}

#[test]
fn an_answer_is_taken_only_from_the_node_its_exec_went_to() {
    let execs = Execs::default();
    let laptop = NodeId("nd_laptop".to_owned());
    let other = NodeId("nd_other".to_owned());
    let mut answer = execs.wait(&laptop, "r1");
    let result = ExecResultBody {
        request: "r1".to_owned(),
        exit_code: Some(0),
        signal: None,
        timed_out: false,
        stdout: String::new(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: 1,
        not_run: None,
    };
    assert!(execs.answered(&other, result.clone()).is_err());
    assert!(
        answer.try_recv().is_err(),
        "another node's answer is dropped"
    );
    execs.answered(&laptop, result.clone()).unwrap();
    assert_eq!(answer.try_recv().unwrap(), result);
    assert!(
        execs.answered(&laptop, result).is_err(),
        "answered once, the request waits no more"
    );
}

/// The round trip: the central sends `exec` on the node's uplink, the node runs it, its `exec_result` comes back.
#[tokio::test]
async fn the_central_runs_a_command_on_a_node_and_reads_its_result() {
    let node = link_fake_node(Arc::new(Mutex::new(testdb())), LAPTOP, &[]).await;
    let mut exec = sh("echo \"$1 from $(pwd -P)\"; cat");
    exec.argv.push("sh".to_owned());
    exec.argv.push("hello".to_owned());
    exec.stdin = Some("piped".to_owned());
    exec.request = "chosen-by-the-caller".to_owned();
    let result = node.links.exec(LAPTOP, exec).await.unwrap();
    let home = node.sessions.path().canonicalize().unwrap();
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    assert_eq!(
        result.stdout,
        format!("hello from {}\npiped", home.display())
    );
    let sent = node.execs.lock().unwrap()[0].clone();
    assert_eq!(result.request, sent.request);
    assert_ne!(sent.request, "chosen-by-the-caller", "the central mints it");
}

#[tokio::test]
async fn the_central_refuses_a_node_that_is_offline_or_takes_no_exec() {
    let db = Arc::new(Mutex::new(testdb()));
    let links = Links::on_testdb(Arc::new(FakeClock::new(1_000.0)));
    let old = link_fake_node_on(
        Arc::clone(&links),
        Arc::clone(&db),
        LAPTOP,
        &[],
        FakeCaps {
            exec: 0,
            ..FakeCaps::FULL
        },
    )
    .await;
    let refused = links.exec(LAPTOP, sh("true")).await.unwrap_err();
    assert!(
        refused.message().contains("names no caps.exec"),
        "{refused:?}"
    );
    let unknown = links.exec("nowhere", sh("true")).await.unwrap_err();
    assert!(unknown.message().contains("is not online"), "{unknown:?}");
    let bad = ExecBody {
        timeout_s: 0,
        ..sh("true")
    };
    let refused = links.exec(LAPTOP, bad).await.unwrap_err();
    assert!(refused.message().contains("1 to 600 s"), "{refused:?}");
    assert!(
        old.execs.lock().unwrap().is_empty(),
        "nothing reached the node"
    );
}
