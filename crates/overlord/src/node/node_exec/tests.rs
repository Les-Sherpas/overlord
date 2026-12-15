#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! `node exec`: the node's run of one command (exit code, streams, stdin, cwd, timeout, output cap) on this machine's
//! `/bin/sh`, the node's own decision before it (`nodes.exec`, the read-only allowlist, the node's confirm, the audit
//! log), and the round trip from the central's [`Links::exec`] to an in-process fake node and back.

use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_db::testdb;
use overlord_node_proto::{
    EXEC_OUTPUT_MAX_BYTES, ExecBody, ExecMode, ExecModeBody, ExecModeResultBody, ExecResultBody,
    NodeId,
};
use serde_json::Value;

use super::{Answers, EXEC_AUDIT, NodeExecs, exec_problem, read_only, run};
use crate::node::link::Links;
use crate::node::local_approval::{Confirmed, FakeConfirm, LocalConfirm, NoConfirm, NodeLocal};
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

fn argv(words: &[&str]) -> ExecBody {
    ExecBody {
        argv: words.iter().map(|w| (*w).to_owned()).collect(),
        ..sh("")
    }
}

/// A node's `exec`s in a directory of their own: its home, its `overlordd.json` and its audit log there.
struct Node {
    execs: NodeExecs,
    dir: tempfile::TempDir,
}

impl Node {
    /// A node whose confirm is `confirm`.
    fn with(confirm: Arc<dyn LocalConfirm>) -> Node {
        let dir = tempfile::tempdir().unwrap();
        let env = env().with("HOME", dir.path().display().to_string()).with(
            "OVERLORD_DAEMON_CONFIG",
            dir.path().join("overlordd.json").display().to_string(),
        );
        let local = NodeLocal::with(confirm, &dir.path().join("state"));
        Node {
            execs: NodeExecs::new(env, "https://central.test", local),
            dir,
        }
    }

    /// This node's `overlordd.json` holds `nodes.exec` = `value`.
    fn set_exec(&self, value: &str) {
        std::fs::write(
            self.dir.path().join("overlordd.json"),
            format!("{{\"nodes.exec\": \"{value}\"}}\n"),
        )
        .unwrap();
    }

    /// This node's `nodes.exec` as its `overlordd.json` holds it.
    fn mode(&self) -> ExecMode {
        crate::config::daemon::node_exec_mode(&self.execs.env).unwrap()
    }

    /// The central asks this node for `mode`.
    async fn ask_mode(&self, mode: ExecMode) -> ExecModeResultBody {
        self.execs
            .set_mode(&ExecModeBody {
                request: "m1".to_owned(),
                mode,
            })
            .await
    }

    fn audit_path(&self) -> std::path::PathBuf {
        self.dir.path().join("state").join(EXEC_AUDIT)
    }

    /// The audit log's lines, each its JSON object.
    fn audit(&self) -> Vec<Value> {
        std::fs::read_to_string(self.audit_path())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The audit log's `(event, decision)` of each line.
    fn decisions(&self) -> Vec<(String, String)> {
        self.audit()
            .iter()
            .map(|line| {
                (
                    line["event"].as_str().unwrap().to_owned(),
                    line["decision"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn marker(&self) -> std::path::PathBuf {
        self.dir.path().join("ran")
    }

    /// A command that leaves [`Node::marker`] when it runs.
    fn touching(&self) -> ExecBody {
        ExecBody {
            cwd: Some(self.dir.path().display().to_string()),
            ..sh("touch ran")
        }
    }
}

fn pair(event: &str, decision: &str) -> (String, String) {
    (event.to_owned(), decision.to_owned())
}

#[tokio::test]
async fn an_allowlisted_argv_runs_with_no_confirm_and_is_recorded() {
    let confirm = FakeConfirm::answering(Confirmed::Denied);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    let result = node.execs.answer(&argv(&["uname", "-s"])).await;
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    assert!(!result.stdout.trim().is_empty(), "{result:?}");
    let result = node.execs.answer(&argv(&["date", "-u", "+%Y"])).await;
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    assert_eq!(confirm.shown(), Vec::new(), "no dialog for the allowlist");
    assert_eq!(
        node.decisions(),
        [
            pair("started", "allowlisted"),
            pair("ended", "allowlisted"),
            pair("started", "allowlisted"),
            pair("ended", "allowlisted"),
        ]
    );
    let ended = &node.audit()[1];
    assert_eq!(ended["argv"], serde_json::json!(["uname", "-s"]));
    assert_eq!(ended["exit_code"], 0);
    assert_eq!(ended["cwd"], node.dir.path().display().to_string());
    let mode = std::fs::metadata(node.audit_path())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
}

#[test]
fn the_allowlist_takes_only_a_bare_listed_program_with_its_flags_and_no_stdin() {
    assert!(read_only(&argv(&["uname", "-a"])).is_some());
    assert!(read_only(&argv(&["whoami"])).is_some());
    let mut with_stdin = argv(&["uname"]);
    with_stdin.stdin = Some(String::new());
    for (exec, why) in [
        (sh("uname"), "the shell form"),
        (argv(&["/usr/bin/uname"]), "a program named by its path"),
        (argv(&["./uname"]), "a relative path"),
        (argv(&["uname", "/etc/passwd"]), "an operand"),
        (argv(&["uname", "-s", "--", "x"]), "an unlisted argument"),
        (argv(&["date", "-f", "/etc/passwd"]), "date reading a file"),
        (argv(&["date", "-r", "/etc/passwd"]), "date naming a file"),
        (argv(&["df", "/"]), "df given a path"),
        (with_stdin, "stdin"),
        (argv(&["ls", "/home"]), "a file lister"),
        (argv(&["ps"]), "a process lister"),
        (argv(&["which", "sh"]), "a path lookup"),
        (argv(&["env"]), "an environment dumper"),
    ] {
        assert_eq!(read_only(&exec), None, "{why}");
    }
}

/// What reads a file or a secret is never on the allowlist: each asks the node's confirm, which shows the full argv.
#[tokio::test]
async fn reading_a_file_or_a_secret_asks_the_confirm_and_shows_the_full_argv() {
    let confirm = FakeConfirm::answering(Confirmed::Denied);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    let mut piped = argv(&["uname", "-s"]);
    piped.stdin = Some("a script the dialog shows\n".to_owned());
    let cases = [
        (argv(&["ls", "/home/loup/.ssh"]), "ls /home/loup/.ssh"),
        (
            argv(&["cat", "/home/loup/.ssh/id_ed25519"]),
            "cat /home/loup/.ssh/id_ed25519",
        ),
        (
            argv(&["security", "find-generic-password", "-w", "-s", "my vault"]),
            "security find-generic-password -w -s 'my vault'",
        ),
        (argv(&["printenv"]), "printenv"),
        (argv(&["ps", "-axww"]), "ps -axww"),
        (sh("echo hi; id"), "/bin/sh -c 'echo hi; id'"),
        (argv(&["/usr/bin/uname"]), "/usr/bin/uname"),
        (piped, "uname -s"),
    ];
    for (exec, quoted) in &cases {
        let result = node.execs.answer(exec).await;
        assert_eq!((result.exit_code, result.signal), (None, None), "{quoted}");
        assert!(
            result.not_run.as_deref().unwrap().contains("denied"),
            "{result:?}"
        );
        let shown = confirm.shown().pop().unwrap();
        assert!(
            shown.text.contains(&format!("\n\n{quoted}\n\n")),
            "{quoted}: {}",
            shown.text
        );
        assert!(
            shown.text.contains("https://central.test"),
            "{}",
            shown.text
        );
        assert!(
            shown.text.contains(&node.dir.path().display().to_string()),
            "{}",
            shown.text
        );
    }
    assert_eq!(confirm.shown().len(), cases.len());
    let piped_shown = &confirm.shown()[cases.len() - 1].text;
    assert!(
        piped_shown.contains("26 bytes, in full:\n<<< stdin >>>\na script the dialog shows\n"),
        "{piped_shown}"
    );
    assert!(
        node.decisions()
            .iter()
            .all(|d| *d == pair("refused", "denied")),
        "{:?}",
        node.decisions()
    );
}

#[tokio::test]
async fn an_approved_command_runs_once_the_user_approved_it_on_the_node() {
    let confirm = FakeConfirm::answering(Confirmed::Approved);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    let result = node.execs.answer(&node.touching()).await;
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    assert!(node.marker().exists());
    assert_eq!(confirm.shown().len(), 1);
    assert_eq!(
        confirm.shown()[0].title,
        "Overlord: run a command on this computer?"
    );
    assert_eq!(
        node.decisions(),
        [pair("started", "approved"), pair("ended", "approved")]
    );
}

#[tokio::test]
async fn a_command_denied_cancelled_unanswered_or_with_no_approver_runs_nothing() {
    let answers: [(Arc<dyn LocalConfirm>, &str, &str); 5] = [
        (
            FakeConfirm::answering(Confirmed::Denied),
            "denied",
            "denied",
        ),
        (
            FakeConfirm::answering(Confirmed::Cancelled),
            "cancelled",
            "cancelled",
        ),
        (
            FakeConfirm::answering(Confirmed::TimedOut),
            "timed_out",
            "nobody answered",
        ),
        (
            FakeConfirm::answering(Confirmed::Unavailable),
            "unavailable",
            "no local approver",
        ),
        (
            Arc::new(NoConfirm),
            "unavailable",
            "only the read-only allowlist runs",
        ),
    ];
    for (confirm, decision, says) in answers {
        let node = Node::with(confirm);
        let result = node.execs.answer(&node.touching()).await;
        assert!(
            result.not_run.as_deref().unwrap().contains(says),
            "{decision}: {result:?}"
        );
        assert!(!node.marker().exists(), "{decision}: it ran");
        assert_eq!(node.decisions(), [pair("refused", decision)]);
        assert_eq!(node.audit()[0]["not_run"], result.not_run.unwrap().as_str());
    }
    let node = Node::with(Arc::new(NoConfirm));
    assert_eq!(
        node.execs.answer(&argv(&["whoami"])).await.exit_code,
        Some(0),
        "with no approver, the allowlist still runs"
    );
}

#[tokio::test]
async fn nodes_exec_off_refuses_every_command_the_allowlist_included() {
    let confirm = FakeConfirm::answering(Confirmed::Approved);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    node.set_exec("off");
    for exec in [argv(&["uname"]), node.touching()] {
        let result = node.execs.answer(&exec).await;
        let why = result.not_run.as_deref().unwrap();
        assert!(why.contains("nodes.exec is off"), "{why}");
        assert!(why.contains("overlordd.json"), "{why}");
    }
    assert!(!node.marker().exists());
    assert_eq!(confirm.shown(), Vec::new(), "nothing is asked");
    assert_eq!(
        node.decisions(),
        [pair("refused", "off"), pair("refused", "off")]
    );

    node.set_exec("yes please");
    let result = node.execs.answer(&argv(&["uname"])).await;
    assert!(
        result
            .not_run
            .as_deref()
            .unwrap()
            .contains("is not one of approve, unattended, off"),
        "an unknown value refuses: {result:?}"
    );
    node.set_exec("approve");
    assert_eq!(
        node.execs.answer(&argv(&["uname"])).await.exit_code,
        Some(0)
    );
}

#[tokio::test]
async fn unattended_runs_any_command_with_no_confirm_and_approve_still_asks() {
    let confirm = FakeConfirm::answering(Confirmed::Denied);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    assert_eq!(node.mode(), ExecMode::Approve, "approve is the default");
    let asked = node.execs.answer(&node.touching()).await;
    assert!(
        asked.not_run.as_deref().unwrap().contains("denied"),
        "{asked:?}"
    );
    assert!(!node.marker().exists());
    assert_eq!(confirm.shown().len(), 1, "the default asks the node's user");

    node.set_exec("unattended");
    let result = node.execs.answer(&node.touching()).await;
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    assert!(node.marker().exists());
    let piped = ExecBody {
        stdin: Some("read from stdin\n".to_owned()),
        ..sh("cat")
    };
    assert_eq!(node.execs.answer(&piped).await.stdout, "read from stdin\n");
    assert_eq!(confirm.shown().len(), 1, "no dialog once unattended");
    assert_eq!(
        node.decisions()[1..],
        [
            pair("started", "unattended"),
            pair("ended", "unattended"),
            pair("started", "unattended"),
            pair("ended", "unattended"),
        ]
    );

    node.set_exec("approve");
    let asked = node.execs.answer(&node.touching()).await;
    assert!(
        asked.not_run.is_some(),
        "back to approve, it asks: {asked:?}"
    );
    assert_eq!(confirm.shown().len(), 2);
}

/// The central's `exec_mode` loosens the node's mode only once its user approved it there; it tightens it at once.
#[tokio::test]
async fn a_mode_that_lets_more_run_is_set_only_once_the_user_approves_it_on_the_node() {
    let confirm = FakeConfirm::answering(Confirmed::Approved);
    let node = Node::with(Arc::<FakeConfirm>::clone(&confirm));
    let answer = node.ask_mode(ExecMode::Unattended).await;
    assert_eq!(
        answer,
        ExecModeResultBody {
            request: "m1".to_owned(),
            mode: ExecMode::Unattended,
            not_set: None,
        }
    );
    assert_eq!(node.mode(), ExecMode::Unattended);
    let shown = confirm.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0].title,
        "Overlord: let the central run commands here without asking?"
    );
    for says in [
        "https://central.test",
        "from approve to unattended",
        "Password manager grants (1Password, Bitwarden) still ask you here",
    ] {
        assert!(shown[0].text.contains(says), "{says}: {}", shown[0].text);
    }

    for (mode, why) in [
        (ExecMode::Approve, "back to approve"),
        (ExecMode::Off, "off"),
    ] {
        let answer = node.ask_mode(mode).await;
        assert_eq!((answer.mode, answer.not_set), (mode, None), "{why}");
        assert_eq!(node.mode(), mode, "{why}");
    }
    assert_eq!(confirm.shown().len(), 1, "tightening asks nothing");
    let modes: Vec<(String, String)> = node
        .audit()
        .iter()
        .map(|line| {
            assert_eq!(line["event"], "mode");
            (
                line["decision"].as_str().unwrap().to_owned(),
                line["to"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        modes,
        [
            pair("approved", "unattended"),
            pair("tightened", "approve"),
            pair("tightened", "off"),
        ]
    );
}

#[tokio::test]
async fn a_loosening_the_node_does_not_confirm_keeps_its_mode_and_says_why() {
    let answers: [(Arc<dyn LocalConfirm>, &str); 5] = [
        (FakeConfirm::answering(Confirmed::Denied), "denied"),
        (FakeConfirm::answering(Confirmed::Cancelled), "cancelled"),
        (
            FakeConfirm::answering(Confirmed::TimedOut),
            "nobody answered",
        ),
        (
            FakeConfirm::answering(Confirmed::Unavailable),
            "no local approver",
        ),
        (Arc::new(NoConfirm), "no local approver"),
    ];
    for (confirm, says) in answers {
        let node = Node::with(confirm);
        let answer = node.ask_mode(ExecMode::Unattended).await;
        assert_eq!(answer.mode, ExecMode::Approve, "{says}");
        let why = answer.not_set.unwrap();
        assert!(
            why.contains(says) && why.contains("nodes.exec stays approve"),
            "{says}: {why}"
        );
        assert_eq!(node.mode(), ExecMode::Approve, "{says}: written");
        node.set_exec("off");
        let answer = node.ask_mode(ExecMode::Approve).await;
        assert_eq!(
            answer.mode,
            ExecMode::Off,
            "{says}: off is lifted only on the node"
        );
    }
}

#[tokio::test]
async fn a_command_whose_audit_line_cannot_be_written_does_not_run() {
    let node = Node::with(FakeConfirm::answering(Confirmed::Approved));
    std::fs::create_dir_all(node.audit_path()).unwrap();
    let result = node.execs.answer(&node.touching()).await;
    assert!(
        result.not_run.as_deref().unwrap().contains("audit log"),
        "{result:?}"
    );
    assert!(!node.marker().exists());
    let result = node.execs.answer(&argv(&["uname"])).await;
    assert!(result.not_run.is_some(), "the allowlist too: {result:?}");
}

#[tokio::test]
async fn a_command_never_sees_the_password_managers_sessions() {
    let home = tempfile::tempdir().unwrap();
    let env = env()
        .with("OP_SESSION_my", "op-token")
        .with("OP_SERVICE_ACCOUNT_TOKEN", "ops-token")
        .with("BW_SESSION", "bw-token")
        .with("SUDO_ASKPASS", "/tmp/askpass")
        .with("KEPT", "kept");
    let result = run(&sh("env"), &env, home.path()).await;
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    for token in ["op-token", "ops-token", "bw-token", "/tmp/askpass"] {
        assert!(!result.stdout.contains(token), "{token}: {}", result.stdout);
    }
    assert!(result.stdout.contains("KEPT=kept"), "{}", result.stdout);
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
    let node = Node::with(FakeConfirm::answering(Confirmed::Approved));
    let execs = Arc::new(node.execs);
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
    let execs = Answers::<ExecResultBody>::default();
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
