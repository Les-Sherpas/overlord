//! The supervisor against `fake-agent`. A start is a handshake and a status, a crash
//! (here a SIGKILL) restarts once at the backoff boundary on the recorded session, a SIGTERM from outside is never
//! restarted; the asks and the fresh session. Time is a `FakeClock` moved by the test (TS's `t + 1000` is
//! `advance(1000 ms)` then `tick()`). Plus the new cases of the quiet point (plan Task 4): the handshake's filter, the
//! running calls and `wait_quiet`.

use crate::tests::rpc_support as support;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::poll_fn;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::mesh::{Irc, RecordingIrc};
use crate::rpc::agent_commands::{AgentCommand, QueuedMessageQueue};
use crate::rpc::backend::{ReassignChild, ReassignTarget};
use crate::rpc::hosting::records_on;
use crate::rpc::on_runtime::OnRuntime;
use crate::rpc::owner_review::ReviewSink;
use crate::rpc::supervisor::process::{Launch, Processes, Spawned};
use crate::rpc::supervisor::store::{ProcessReader, StoredEntry, read_store, write_store};
use crate::rpc::supervisor::tmpdir::{ORPHAN_AGE, ROOT_NAME as TMP_ROOT_NAME};
use crate::rpc::supervisor::{
    QUIET_BOUND, QUIET_EVENTS, RECORD_SWEEP, RESTART_CAP, STABLE_SECONDS, STOP_TIMEOUT,
    SessionRecords,
};
use crate::rpc::{Backend, StatusReply, Supervisor, WatchFrame, WatchStream};
use crate::store::sessions::{NewSession, NoRecord, add_worker, no_record, retire_worker};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::fake_agent::FakeProcesses;
use crate::tests::fake_agent::script::{Assistant, Block, BlockKind, On, Script, Tool, Turn};
use overlord_core::{Clock, Error, FakeClock};
use overlord_db::{Db, testdb};
use overlord_node_proto::session::{
    AskReply, OwnerReviewMethod, OwnerReviewRequest, OwnerReviewVerdict, SpawnSpec,
    StreamingBehavior,
};
use rustix::process::Signal;
use serde_json::{Value, json};
use support::{
    AskAnswer, Asks, Fake, Logs, SESSION, T0, argvs, from_mode, recorded, sleepers_above, spec,
    supervisor, until_logged,
};
use tokio::io::{AsyncReadExt as _, DuplexStream};
use tokio::sync::{Notify, oneshot};

fn clock() -> FakeClock {
    FakeClock::new(T0)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The message the former native agent appended on opening a session whose previous process exited mid-turn: a session
/// it cut before the upgrade to omp still resumes.
fn exited_message() -> Value {
    json!({
        "message": {
            "content": [],
            "errorMessage": "Previous agent process exited before completing the turn.",
            "role": "assistant",
            "stopReason": "aborted",
        },
        "type": "message",
    })
}

async fn pid_of(sup: &Supervisor) -> u32 {
    sup.foreground(SESSION).await.unwrap().unwrap().pid
}

fn status_of(reply: StatusReply) -> overlord_node_proto::session::SessionStatus {
    reply.status.unwrap()
}

#[tokio::test]
async fn passes_the_launch_env_to_the_child_so_it_knows_whose_session_it_is() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let mut s = spec(&fake);
    s.env
        .insert("OVERLORD_SESSION".to_owned(), SESSION.to_owned());
    sup.start(&s).await.unwrap();
    let first = recorded(&fake)
        .into_iter()
        .find(|e| e["argv"].is_array())
        .unwrap();
    assert_eq!(first["overlordSession"], SESSION);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn queue_commands_queue_report_and_take_a_message_through_the_fake() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    sup.command(
        SESSION,
        &AgentCommand::FollowUp {
            message: "then rebase".to_owned(),
            images: Vec::new(),
        },
    )
    .await
    .unwrap();
    sup.command(
        SESSION,
        &AgentCommand::FollowUp {
            message: "tell me when it is live".to_owned(),
            images: Vec::new(),
        },
    )
    .await
    .unwrap();
    let state = sup.command(SESSION, &AgentCommand::GetState).await.unwrap();
    assert_eq!(
        state["queuedMessages"]["followUp"],
        json!(["then rebase", "tell me when it is live"])
    );
    let removed = sup
        .command(
            SESSION,
            &AgentCommand::RemoveQueuedMessage {
                message: "then rebase".to_owned(),
                queue: QueuedMessageQueue::FollowUp,
            },
        )
        .await
        .unwrap();
    assert_eq!(removed["removed"], json!(true));
    let gone = sup
        .command(
            SESSION,
            &AgentCommand::RemoveQueuedMessage {
                message: "then rebase".to_owned(),
                queue: QueuedMessageQueue::FollowUp,
            },
        )
        .await
        .unwrap();
    assert_eq!(gone["removed"], json!(false));
    let state = sup.command(SESSION, &AgentCommand::GetState).await.unwrap();
    assert_eq!(
        state["queuedMessages"]["followUp"],
        json!(["tell me when it is live"])
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn starts_a_child_reports_it_ready_with_its_session_and_argv() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let dir = fake.root().to_string_lossy().into_owned();
    sup.home(SESSION, &dir, "probe").await.unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let reply = sup.status(SESSION).await.unwrap();
    assert!(reply.known);
    let status = status_of(reply);
    assert!(status.ready && status.running);
    assert_eq!(status.session, Some(fake.session_text()));
    assert_eq!(status.settled, Some(true));
    assert!(status.pid.is_some());
    assert_eq!(status.cwd, Some(dir));
    assert_eq!(
        from_mode(&status.argv),
        ["--mode", "rpc-ui", "--no-ui", "--model", "m1"]
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn passes_a_role_session_s_procedure_file_to_the_child() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let mut s = spec(&fake);
    s.append_system_prompt = vec!["/b/w.role.md".to_owned()];
    sup.start(&s).await.unwrap();
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert_eq!(
        from_mode(&status.argv),
        [
            "--mode",
            "rpc-ui",
            "--no-ui",
            "--model",
            "m1",
            "--append-system-prompt",
            "/b/w.role.md"
        ]
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn appends_the_brief_file_to_the_child_s_system_prompt() {
    let fake = Fake::new();
    let brief = fake.root().join("brief.md");
    std::fs::write(&brief, "read me first").unwrap();
    let brief = brief.to_string_lossy().into_owned();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let mut s = spec(&fake);
    s.append_system_prompt = vec![brief.clone()];
    sup.start(&s).await.unwrap();
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert_eq!(
        from_mode(&status.argv),
        [
            "--mode",
            "rpc-ui",
            "--no-ui",
            "--model",
            "m1",
            "--append-system-prompt",
            &brief
        ]
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn restarts_a_crashed_child_once_at_1s_resuming_the_session_it_recorded() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(999));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 1);
    clock.advance(ms(1));
    sup.tick().await;
    let started = argvs(&fake);
    assert_eq!(started.len(), 2);
    assert_eq!(
        started[1][started[1].len() - 2..],
        ["--resume".to_owned(), fake.session_text()]
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn starts_a_restore_on_its_session_with_resume_the_flag_agent_accepts_under_mode_rpc() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let mut s = spec(&fake);
    s.restore = Some(fake.session_text());
    sup.start(&s).await.unwrap();
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert!(status.ready && status.running);
    assert_eq!(status.session, Some(fake.session_text()));
    assert_eq!(
        status.argv[status.argv.len() - 2..],
        ["--resume".to_owned(), fake.session_text()]
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn starts_a_fresh_session_when_the_recorded_one_was_never_written_agent_writes_none_before_its_first_answer()
 {
    let fake = Fake::new();
    let never = fake.root().join("never-answered.jsonl");
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let mut s = spec(&fake);
    s.restore = Some(never.to_string_lossy().into_owned());
    sup.start(&s).await.unwrap();
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert!(status.ready && status.running);
    assert!(!status.argv.contains(&"--resume".to_owned()));
    assert!(logs.has(&format!(
        "rpc: {SESSION}: {} was never written; starting a fresh session",
        never.display()
    )));
    sup.stop(SESSION).await.unwrap();
}

fn resumes(fake: &Fake) -> usize {
    recorded(fake)
        .iter()
        .filter(|e| e["type"] == "resume")
        .count()
}

fn prompts(fake: &Fake) -> Vec<Value> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "prompt")
        .collect()
}

/// A started child restored on the fake's session.
async fn restored(fake: &Fake) -> Supervisor {
    let (sup, _, _) = supervisor(fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let mut s = spec(fake);
    s.restore = Some(fake.session_text());
    sup.start(&s).await.unwrap();
    sup
}

#[tokio::test]
async fn continues_an_interrupted_turn_after_resume_only_when_the_session_is_not_settled() {
    let fake = Fake::new().with("FAKE_AGENT_SETTLED", "false");
    let sup = restored(&fake).await;
    sup.stop(SESSION).await.unwrap();
    assert_eq!(resumes(&fake), 1);
}

#[tokio::test]
async fn continues_a_turn_its_previous_process_was_killed_in_the_agent_closes_it_on_load_and_reads_settled()
 {
    let fake = Fake::new().with("FAKE_AGENT_INTERRUPTED", "1");
    let sup = restored(&fake).await;
    sup.stop(SESSION).await.unwrap();
    assert_eq!(resumes(&fake), 1);
}

#[tokio::test]
async fn never_resumes_a_cut_turn_the_session_already_went_on_from() {
    let fake = Fake::new();
    let later = json!({
        "message": { "content": [], "role": "assistant", "stopReason": "stop" },
        "type": "message",
    });
    std::fs::write(&fake.session, format!("{}\n{later}\n", exited_message())).unwrap();
    let sup = restored(&fake).await;
    sup.stop(SESSION).await.unwrap();
    assert_eq!(resumes(&fake), 0);
}

#[tokio::test]
async fn never_sends_resume_to_a_settled_session_that_would_start_a_turn_of_its_own() {
    let fake = Fake::new().with("FAKE_AGENT_SETTLED", "true");
    let sup = restored(&fake).await;
    sup.stop(SESSION).await.unwrap();
    assert_eq!(resumes(&fake), 0);
}

#[tokio::test]
async fn prompts_a_cut_turn_on_when_the_agent_has_nothing_to_resume_a_session_no_user_message_started()
 {
    let fake = Fake::new()
        .with("FAKE_AGENT_INTERRUPTED", "1")
        .with("FAKE_AGENT_RESUME", "nothing");
    let sup = restored(&fake).await;
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert!(status.ready && status.running);
    assert_eq!(status.session, Some(fake.session_text()));
    sup.stop(SESSION).await.unwrap();
    let prompts = prompts(&fake);
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0]["message"].as_str().unwrap().contains("restart"));
}

#[tokio::test]
async fn doubles_the_delay_when_the_restart_crashes_too() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    sup.tick().await;
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1999));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 2);
    clock.advance(ms(1));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 3);
    sup.stop(SESSION).await.unwrap();
}

/// The cap counts fast deaths only: a session up `STABLE_SECONDS` between its crashes restarts at 1 s every time, past
/// any number of crashes, and is never marked failed.
#[tokio::test]
async fn a_session_that_runs_a_while_between_crashes_always_restarts_and_never_fails() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let crashes = usize::try_from(RESTART_CAP).unwrap() + 2;
    let stable = Duration::from_secs_f64(STABLE_SECONDS);
    for n in 0..crashes {
        clock.advance(stable);
        fake.kill(pid_of(&sup).await, Signal::KILL);
        exits.next().await;
        clock.advance(ms(1000));
        sup.tick().await;
        assert_eq!(argvs(&fake).len(), n + 2);
    }
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert!(status.running);
    assert_eq!(status.failed, None);
    assert!(!logs.lines().iter().any(|l| l.contains("not restarted")));
    sup.stop(SESSION).await.unwrap();
}

/// A fake process whose signal handler reports SIGTERM as the exit code 143 rather than the signal itself.
#[derive(Debug)]
struct ExitCodeOnTerm(Arc<FakeProcesses>);

impl ProcessReader for ExitCodeOnTerm {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        self.0.argv(pid)
    }
}

impl Processes for ExitCodeOnTerm {
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned> {
        let mut child = self.0.spawn(launch)?;
        let exit = child.exit;
        child.exit = Box::pin(async move {
            let status = exit.await?;
            if status.signal() == Some(Signal::TERM.as_raw()) {
                Ok(ExitStatus::from_raw(143 << 8))
            } else {
                Ok(status)
            }
        });
        Ok(child)
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        self.0.signal(pid, signal)
    }
}

/// Script failures and observe the actual signals attempted by the supervisor.
#[derive(Debug)]
struct ReassignProcesses {
    process: Arc<FakeProcesses>,
    signals: Mutex<Vec<(u32, Signal)>>,
    reject_term: bool,
    wait_fails: bool,
    drain: Mutex<Option<(DuplexStream, oneshot::Sender<()>)>>,
}

impl ReassignProcesses {
    fn new(fake: &Fake) -> Self {
        Self {
            process: Arc::clone(&fake.processes),
            signals: Mutex::default(),
            reject_term: false,
            wait_fails: false,
            drain: Mutex::default(),
        }
    }
}

impl ProcessReader for ReassignProcesses {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        self.process.argv(pid)
    }
}

impl Processes for ReassignProcesses {
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned> {
        let Spawned {
            pid,
            stdin,
            mut stdout,
            stderr,
            exit,
        } = self.process.spawn(launch)?;
        let drained = self.drain.lock().unwrap().take();
        let reaped = if let Some((tail, reaped)) = drained {
            stdout = Box::new(stdout.chain(tail));
            Some(reaped)
        } else {
            None
        };
        let wait_fails = self.wait_fails;
        let exit = Box::pin(async move {
            let status = exit.await?;
            if let Some(reaped) = reaped {
                let _ = reaped.send(());
            }
            if wait_fails {
                Err(io::Error::other("synthetic wait failure after TERM"))
            } else {
                Ok(status)
            }
        });
        Ok(Spawned {
            pid,
            stdin,
            stdout,
            stderr,
            exit,
        })
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        self.signals.lock().unwrap().push((pid, signal));
        !(self.reject_term && signal == Signal::TERM) && self.process.signal(pid, signal)
    }
}

async fn selected_child(sup: &Supervisor) -> ReassignChild {
    let ReassignTarget::Local(child) = sup.reassign_target(SESSION).await.unwrap() else {
        panic!("no local child");
    };
    child
}

#[tokio::test]
async fn reassign_stale_generation_cannot_signal_the_replacement() {
    let fake = Fake::new();
    let clock = clock();
    let processes = Arc::new(ReassignProcesses::new(&fake));
    let (sup, _, _) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
    sup.start(&spec(&fake)).await.unwrap();
    let stale = selected_child(&sup).await;

    sup.stop_for_relaunch(SESSION).await.unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    processes.signals.lock().unwrap().clear();

    let result = sup.term_for_reassign(SESSION, stale, ms(1000)).await;
    assert!(matches!(result, Err(Error::Refused { .. })));
    assert!(processes.signals.lock().unwrap().is_empty());
    assert_eq!(pid_of(&sup).await, pid);

    let child = selected_child(&sup).await;
    assert_eq!(
        sup.term_for_reassign(SESSION, child, ms(1000)).await,
        Ok(pid)
    );
    assert_eq!(*processes.signals.lock().unwrap(), [(pid, Signal::TERM)]);
}

#[tokio::test]
async fn reassign_cannot_signal_a_restarted_child_of_the_same_entry() {
    let fake = Fake::new();
    let clock = clock();
    let processes = Arc::new(ReassignProcesses::new(&fake));
    let (sup, _, mut exits) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let stale = selected_child(&sup).await;

    let old_pid = pid_of(&sup).await;
    fake.kill(old_pid, Signal::KILL);
    assert_eq!(exits.next().await, SESSION);
    clock.advance(ms(1000));
    sup.tick().await;
    let replacement = selected_child(&sup).await;
    let pid = pid_of(&sup).await;
    assert_ne!(pid, old_pid);
    // `tick` restarts the backed-off entry rather than opening a new home.
    assert_ne!(stale, replacement);

    let result = sup.term_for_reassign(SESSION, stale, ms(1000)).await;
    assert!(matches!(result, Err(Error::Refused { .. })));
    assert!(processes.signals.lock().unwrap().is_empty());
    assert_eq!(pid_of(&sup).await, pid);
}

#[tokio::test]
async fn reassign_cannot_signal_a_reaped_child_while_stdout_still_drains() {
    let fake = Fake::new();
    let clock = clock();
    let (keep_stdout_open, tail) = tokio::io::duplex(16);
    let (reaped, wait_returned) = oneshot::channel();
    let processes = Arc::new(ReassignProcesses {
        drain: Mutex::new(Some((tail, reaped))),
        ..ReassignProcesses::new(&fake)
    });
    let (sup, _, mut exits) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
    sup.start(&spec(&fake)).await.unwrap();
    let child = selected_child(&sup).await;
    fake.kill(pid_of(&sup).await, Signal::TERM);
    wait_returned.await.unwrap();

    assert!(matches!(
        sup.reassign_target(SESSION).await,
        Err(Error::Refused { .. })
    ));
    let result = sup.term_for_reassign(SESSION, child, ms(1000)).await;
    assert!(matches!(result, Err(Error::Refused { .. })));
    drop(keep_stdout_open);
    assert_eq!(exits.next().await, SESSION);
    assert_eq!(
        sup.reassign_target(SESSION).await,
        Ok(ReassignTarget::NoChild)
    );
    // Fresh calls see no child; an in-flight call with the old selection still refuses.
    let result = sup.term_for_reassign(SESSION, child, ms(1000)).await;
    assert!(matches!(result, Err(Error::Refused { .. })));
    assert!(processes.signals.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reassign_unsent_when_signal_is_rejected_unknown_when_exit_wait_fails() {
    for reject_term in [true, false] {
        let fake = Fake::new();
        let clock = clock();
        let processes = Arc::new(ReassignProcesses {
            reject_term,
            wait_fails: true,
            ..ReassignProcesses::new(&fake)
        });
        let (sup, _, mut exits) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
        sup.start(&spec(&fake)).await.unwrap();
        let pid = pid_of(&sup).await;
        let child = selected_child(&sup).await;
        let result = sup.term_for_reassign(SESSION, child, ms(1000)).await;
        if reject_term {
            assert!(matches!(result, Err(Error::Refused { .. })));
            assert_eq!(pid_of(&sup).await, pid);
            fake.kill(pid, Signal::TERM);
        } else {
            assert!(matches!(result, Err(Error::Unanswered(_))));
        }
        assert_eq!(*processes.signals.lock().unwrap(), [(pid, Signal::TERM)]);
        assert_eq!(exits.next().await, SESSION);
    }
}

async fn consume_reassign_request(sup: &Supervisor) {
    tokio::time::timeout(ms(1000), async {
        while sup.has_pending_reassign_term(SESSION) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("child task did not consume the TERM request");
}

#[tokio::test]
async fn reassign_canceling_or_expiring_while_queued_never_sends_late_term() {
    let fake = Fake::new();
    let clock = clock();
    let processes = Arc::new(ReassignProcesses::new(&fake));
    let (sup, _, _) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
    sup.start(&spec(&fake)).await.unwrap();
    let child = selected_child(&sup).await;
    let pid = pid_of(&sup).await;
    // Poll once on the current thread without letting the child task consume either request.
    let mut canceled = sup.term_for_reassign(SESSION, child, ms(1000));
    poll_fn(|cx| {
        assert!(canceled.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    drop(canceled);
    consume_reassign_request(&sup).await;

    let mut expiring = sup.term_for_reassign(SESSION, child, ms(1000));
    poll_fn(|cx| {
        assert!(expiring.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    clock.advance(ms(1000));
    consume_reassign_request(&sup).await;
    let result = expiring.await;
    assert!(matches!(result, Err(Error::Refused { .. })));
    assert!(processes.signals.lock().unwrap().is_empty());

    let mut expiring = sup.term_for_reassign(SESSION, child, ms(1000));
    poll_fn(|cx| {
        assert!(expiring.as_mut().poll(cx).is_pending());
        assert!(sup.has_pending_reassign_term(SESSION));
        clock.advance(ms(1000));
        assert!(matches!(
            expiring.as_mut().poll(cx),
            std::task::Poll::Ready(Err(Error::Refused { .. }))
        ));
        assert!(sup.has_pending_reassign_term(SESSION));
        std::task::Poll::Ready(())
    })
    .await;
    consume_reassign_request(&sup).await;
    assert!(processes.signals.lock().unwrap().is_empty());

    assert_eq!(
        sup.term_for_reassign(SESSION, child, ms(1000)).await,
        Ok(pid)
    );
    assert_eq!(*processes.signals.lock().unwrap(), [(pid, Signal::TERM)]);
}

#[tokio::test]
async fn reassign_admitted_then_timed_out_does_not_escalate_or_claim_a_late_exit() {
    let fake = Fake::new().with("FAKE_AGENT_IGNORE_SIGNALS", "term");
    let clock = clock();
    let processes = Arc::new(ReassignProcesses::new(&fake));
    let (sup, _, mut exits) = supervisor(&fake, &clock, |o| o.processes = processes.clone());
    sup.start(&spec(&fake)).await.unwrap();
    let child = selected_child(&sup).await;
    let pid = pid_of(&sup).await;
    let mut stopping = sup.term_for_reassign(SESSION, child, ms(1000));
    poll_fn(|cx| {
        assert!(stopping.as_mut().poll(cx).is_pending());
        clock.advance(ms(600));
        std::task::Poll::Ready(())
    })
    .await;
    consume_reassign_request(&sup).await;
    assert_eq!(*processes.signals.lock().unwrap(), [(pid, Signal::TERM)]);
    poll_fn(|cx| {
        assert!(stopping.as_mut().poll(cx).is_pending());
        clock.advance(ms(400));
        assert!(matches!(
            stopping.as_mut().poll(cx),
            std::task::Poll::Ready(Err(Error::Unanswered(_)))
        ));
        std::task::Poll::Ready(())
    })
    .await;
    assert_eq!(pid_of(&sup).await, pid);
    fake.kill(pid, Signal::KILL);
    assert_eq!(exits.next().await, SESSION);
    assert_eq!(*processes.signals.lock().unwrap(), [(pid, Signal::TERM)]);
}

#[tokio::test]
async fn decoder_interruption_resumes_after_backoff_but_external_term_does_not() {
    for term_as_exit_code in [false, true] {
        let fake = Fake::new().with("FAKE_AGENT_V2", "1");
        let clock = clock();
        let (sup, _, mut exits) = supervisor(&fake, &clock, |o| {
            if term_as_exit_code {
                o.processes = Arc::new(ExitCodeOnTerm(Arc::clone(&fake.processes)));
            }
        });
        sup.start(&spec(&fake)).await.unwrap();
        // This ready v2 child sends an invalid chunk header; the decoder, not a caller, requests SIGTERM.
        fake.processes
            .emit(pid_of(&sup).await, &json!({ "type": "rpc_chunk" }));
        assert_eq!(
            tokio::time::timeout(ms(2000), exits.next()).await.unwrap(),
            SESSION
        );
        let stopped = status_of(sup.status(SESSION).await.unwrap());
        assert!(!stopped.running);
        let session_file = fake.session_text();
        assert_eq!(stopped.session.as_deref(), Some(session_file.as_str()));

        clock.advance(ms(999));
        sup.tick().await;
        assert_eq!(argvs(&fake).len(), 1);
        clock.advance(ms(1));
        sup.tick().await;
        let status = status_of(sup.status(SESSION).await.unwrap());
        assert!(status.running && status.ready);
        assert!(
            status
                .argv
                .ends_with(&["--resume".to_owned(), session_file])
        );
        assert_eq!(argvs(&fake).len(), 2);

        // An external TERM on the replacement must not inherit the earlier child's decoder interruption.
        fake.kill(status.pid.unwrap(), Signal::TERM);
        assert_eq!(exits.next().await, SESSION);
        clock.advance(Duration::from_secs(60));
        sup.tick().await;
        assert!(!sup.status(SESSION).await.unwrap().known);
        assert_eq!(argvs(&fake).len(), 2);
    }
}

#[tokio::test]
async fn an_explicit_stop_overrides_a_decoder_interruption() {
    let fake = Fake::new().with("FAKE_AGENT_IGNORE_SIGNALS", "term");
    let clock = clock();
    let (sup, logs, _) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    fake.processes.emit(pid, &json!({ "type": "rpc_chunk" }));
    logs.until(&format!(
        "rpc: {SESSION} protocol violation (rpc chunk received before protocol negotiation); \
         stopping the child"
    ))
    .await;

    let before = clock.sleepers();
    let stopping = tokio::spawn({
        let sup = sup.clone();
        async move { sup.stop(SESSION).await }
    });
    sleepers_above(&clock, before).await;
    clock.advance(STOP_TIMEOUT);
    assert_eq!(stopping.await.unwrap().unwrap(), None);
    clock.advance(Duration::from_secs(60));
    sup.tick().await;
    assert!(!sup.status(SESSION).await.unwrap().known);
    assert_eq!(argvs(&fake).len(), 1);
}

#[tokio::test]
async fn never_restarts_a_session_another_process_sigtermed() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::TERM);
    exits.next().await;
    clock.advance(Duration::from_secs(60));
    sup.tick().await;
    assert_eq!(
        sup.status(SESSION).await.unwrap(),
        StatusReply {
            known: false,
            status: None
        }
    );
    assert_eq!(argvs(&fake).len(), 1);
    assert!(logs.has(&format!("rpc: {SESSION} exited on SIGTERM: not restarted")));
    // `overlord session set-model` sends the SIGTERM, then starts the session by name: the home it remembered is enough.
    let mut s = spec(&fake);
    s.cwd = None;
    sup.start(&s).await.unwrap();
    assert!(status_of(sup.status(SESSION).await.unwrap()).running);
    assert_eq!(argvs(&fake).len(), 2);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_rename_survives_the_sigterm_and_the_start_by_name_that_set_model_does() {
    let fake = Fake::new();
    let (sup, _, mut exits) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    sup.rename(SESSION, "renamed").await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::TERM);
    exits.next().await;
    let mut s = spec(&fake);
    s.cwd = None;
    s.label = None;
    sup.start(&s).await.unwrap();
    assert_eq!(
        sup.homes().await.unwrap(),
        BTreeMap::from([(SESSION.to_owned(), "renamed".to_owned())])
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn backs_off_a_restart_whose_spawn_throws_instead_of_retrying_on_every_tick() {
    let fake = Fake::new();
    // Not the world's `HOME`: omp's setup on each start writes under it.
    let home = fake.root().join("worktree");
    std::fs::create_dir(&home).unwrap();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    let cwd = home.to_string_lossy().into_owned();
    sup.home(SESSION, &cwd, "probe").await.unwrap();
    let mut s = spec(&fake);
    s.cwd = Some(cwd);
    sup.start(&s).await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    // The worktree goes away while the child is down: the restart at 1s cannot spawn at all.
    std::fs::remove_dir_all(&home).unwrap();
    clock.advance(ms(1000));
    sup.tick().await;
    std::fs::create_dir(&home).unwrap();
    // The failed spawn is the second attempt in a row: its delay is 2s, counted from it.
    clock.advance(ms(1999));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 1);
    clock.advance(ms(1));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 2);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn stop_ends_the_child_and_schedules_nothing() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    assert_eq!(sup.stop(SESSION).await.unwrap(), None);
    assert_eq!(
        sup.status(SESSION).await.unwrap(),
        StatusReply {
            known: false,
            status: None
        }
    );
    clock.advance(Duration::from_secs(60));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 1);
}

/// The temp directory the fake's `n`th child ran on: `TMPDIR`, `TMP` and `TEMP` all name it.
fn tmpdir_of(fake: &Fake, n: usize) -> PathBuf {
    let started: Vec<Value> = recorded(fake)
        .into_iter()
        .filter(|e| e["argv"].is_array())
        .collect();
    let env = &started[n]["env"];
    let dir = env["TMPDIR"].as_str().unwrap();
    assert_eq!(env["TMP"], dir);
    assert_eq!(env["TEMP"], dir);
    PathBuf::from(dir)
}

fn tmp_root(fake: &Fake) -> PathBuf {
    fake.root().join("state").join(TMP_ROOT_NAME)
}

#[tokio::test]
async fn each_session_runs_on_a_private_tmpdir_kept_across_a_crash_and_removed_at_its_stop() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let mine = tmpdir_of(&fake, 0);
    assert_eq!(mine.parent(), Some(tmp_root(&fake).as_path()));
    let meta = std::fs::symlink_metadata(&mine).unwrap();
    assert!(meta.file_type().is_dir());
    assert_eq!(meta.mode() & 0o7777, 0o700);
    std::fs::write(mine.join("pr-body.md"), "mine").unwrap();

    let mut other = spec(&fake);
    other.session = "OtherAgent".to_owned();
    sup.start(&other).await.unwrap();
    let theirs = tmpdir_of(&fake, 1);
    assert_ne!(theirs, mine);
    assert!(theirs.is_dir());

    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    sup.tick().await;
    assert_eq!(tmpdir_of(&fake, 2), mine);
    assert_eq!(
        std::fs::read_to_string(mine.join("pr-body.md")).unwrap(),
        "mine"
    );

    assert_eq!(sup.stop(SESSION).await.unwrap(), None);
    assert!(!mine.exists());
    assert!(theirs.is_dir());
    assert_eq!(sup.stop("OtherAgent").await.unwrap(), None);
    assert!(!theirs.exists());
    assert_eq!(std::fs::read_dir(tmp_root(&fake)).unwrap().count(), 0);
}

#[tokio::test]
async fn a_relaunch_on_the_same_session_keeps_its_tmpdir_and_its_files_and_forget_removes_it() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let mine = tmpdir_of(&fake, 0);
    std::fs::write(mine.join("pr-body.md"), "mine").unwrap();

    assert_eq!(sup.stop_for_relaunch(SESSION).await.unwrap(), None);
    assert!(!sup.status(SESSION).await.unwrap().known);
    assert_eq!(
        std::fs::read_to_string(mine.join("pr-body.md")).unwrap(),
        "mine"
    );
    sup.start(&spec(&fake)).await.unwrap();
    assert_eq!(tmpdir_of(&fake, 1), mine);
    assert_eq!(
        std::fs::read_to_string(mine.join("pr-body.md")).unwrap(),
        "mine"
    );

    assert!(sup.forget(SESSION));
    assert!(!mine.exists());
    assert_eq!(std::fs::read_dir(tmp_root(&fake)).unwrap().count(), 0);
}

#[tokio::test]
async fn overlordd_stopping_keeps_its_sessions_tmpdirs_and_its_next_start_reaps_only_old_orphans() {
    let fake = Fake::new();
    let store = fake.root().join("state/session-host.json");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let (sup, _, _) = supervisor(&fake, &clock(), |o| o.store = Some(store.clone()));
    sup.start(&spec(&fake)).await.unwrap();
    let kept = tmpdir_of(&fake, 0);
    let orphan = tmp_root(&fake).join("GoneAgent.abcdefghij");
    std::fs::create_dir(&orphan).unwrap();
    sup.shutdown().await;
    assert!(kept.is_dir());
    assert!(orphan.is_dir());

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let fresh = FakeClock::new(now.as_secs_f64());
    let (next, _, _) = supervisor(&fake, &fresh, |o| o.store = Some(store.clone()));
    next.load_stored().await;
    assert!(orphan.is_dir(), "an orphan younger than ORPHAN_AGE stays");

    let later = FakeClock::new((now + ORPHAN_AGE).as_secs_f64() + 60.0);
    let (last, logs, _) = supervisor(&fake, &later, |o| o.store = Some(store.clone()));
    last.load_stored().await;
    assert!(kept.is_dir());
    assert!(!orphan.exists());
    assert!(
        logs.has("rpc: 1 orphaned temp directories removed"),
        "{:?}",
        logs.lines()
    );
}

/// A `records` closure for the rows a supervisor test has live: every other named row is [`NoRecord::Absent`], and an
/// environment naming no session holds.
fn live_rows(pairs: &[(&str, &str)]) -> SessionRecords {
    let live: BTreeSet<(String, String)> = pairs
        .iter()
        .map(|(workspace, session)| ((*workspace).to_owned(), (*session).to_owned()))
        .collect();
    Arc::new(move |env| {
        let (Some(key), Some(session)) = (env.get("OVERLORD_KEY"), env.get("OVERLORD_SESSION"))
        else {
            return Ok(None);
        };
        Ok((!live.contains(&(key.clone(), session.clone()))).then_some(NoRecord::Absent))
    })
}

/// A `records` closure whose every read fails, as it does on a db the supervisor cannot reach.
fn unreadable_rows() -> SessionRecords {
    Arc::new(|_| Err(Error::internal("db locked")))
}

/// Until the fake recorded `want` children's argv: a spawned child's thread records it a moment after `resume` returns,
/// so a test that counts starts waits here rather than reading the record too early.
async fn until_argvs(fake: &Fake, want: usize) {
    for _ in 0..2000 {
        if argvs(fake).len() >= want {
            return;
        }
        tokio::task::yield_now().await;
        tokio::time::sleep(ms(1)).await;
    }
    panic!("the fake never ran {want} children: {:?}", recorded(fake));
}

/// One hand-written store entry naming `session` in `workspace`, resumable on the fake's session file.
fn entry(fake: &Fake, session: &str, workspace: &str) -> StoredEntry {
    let mut spec = SpawnSpec::blank(session);
    spec.cwd = Some(fake.root().to_string_lossy().into_owned());
    spec.restore = Some(fake.session_text());
    spec.env = BTreeMap::from([
        ("OVERLORD_SESSION".to_owned(), session.to_owned()),
        ("OVERLORD_KEY".to_owned(), workspace.to_owned()),
    ]);
    StoredEntry {
        label: "probe".to_owned(),
        pid: None,
        session: Some(fake.session_text()),
        spec,
        hibernated: false,
    }
}

/// A store entry whose row is gone or retired is never resumed: it is the ghost of the ticket, a store entry outliving
/// the row a standing spawn renamed away, and its log line names the session and its session file.
#[tokio::test]
async fn load_stored_drops_and_logs_a_session_whose_row_is_gone_and_never_starts_it() {
    let fake = Fake::new();
    let store = fake.root().join("session-host.json");
    write_store(
        &store,
        &BTreeMap::from([
            ("LiveAgent".to_owned(), entry(&fake, "LiveAgent", "/w")),
            ("GhostAgent".to_owned(), entry(&fake, "GhostAgent", "/w")),
        ]),
    )
    .unwrap();
    let (sup, logs, _) = supervisor(&fake, &clock(), |o| {
        o.store = Some(store.clone());
        o.records = Some(live_rows(&[("/w", "LiveAgent")]));
    });
    let to_start = sup.load_stored().await;
    assert_eq!(to_start, ["LiveAgent"]);
    assert_eq!(
        sup.homes()
            .await
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["LiveAgent"]
    );
    assert_eq!(
        logs.lines(),
        [format!(
            "rpc: GhostAgent not resumed: in workspace /w, its workspace has no sessions row for it (removed or \
             renamed to another session), so its token proves nothing and every verb it calls answers 401 (it was \
             retired or removed while its child was stopped or running); session file {}",
            fake.session_text()
        )]
    );
    // Only the live entry holds an entry: the dropped one starts no child even when resumed by name.
    sup.resume(&to_start).await;
    until_argvs(&fake, 1).await;
    sup.resume(&["GhostAgent".to_owned()]).await;
    assert_eq!(argvs(&fake).len(), 1);
    sup.shutdown().await;
}

/// Two store entries naming one live row start one child between them: the load keeps the first and drops the second
/// with a log line, so the row never hosts two agents.
#[tokio::test]
async fn load_stored_starts_one_child_for_two_entries_naming_one_row() {
    let fake = Fake::new();
    let store = fake.root().join("session-host.json");
    // The store's key is not the row's name: both entries name the same session, and one of them is keyed by the name
    // a standing spawn has since renamed away.
    write_store(
        &store,
        &BTreeMap::from([
            ("GhostKey".to_owned(), entry(&fake, "SharedAgent", "/w")),
            ("SharedAgent".to_owned(), entry(&fake, "SharedAgent", "/w")),
        ]),
    )
    .unwrap();
    let (sup, logs, _) = supervisor(&fake, &clock(), |o| {
        o.store = Some(store.clone());
        o.records = Some(live_rows(&[("/w", "SharedAgent")]));
    });
    let to_start = sup.load_stored().await;
    // `BTreeMap` walks the keys in order: `GhostKey` is the first and keeps the row.
    assert_eq!(to_start, ["GhostKey"]);
    assert_eq!(sup.homes().await.unwrap().len(), 1);
    assert_eq!(
        logs.lines(),
        [format!(
            "rpc: SharedAgent is not resumed: its row is already loaded as SharedAgent ({})",
            fake.session_text()
        )]
    );
    // One child, whichever entry the load kept, and a resume of the dropped name starts nothing.
    sup.resume(&to_start).await;
    until_argvs(&fake, 1).await;
    sup.resume(&["SharedAgent".to_owned()]).await;
    assert_eq!(argvs(&fake).len(), 1);
    sup.shutdown().await;
}

/// A db the load cannot read keeps an entry — a session is never silently lost — but still one child per row: the row
/// is claimed whatever the read answered, so the second of two entries naming it starts nothing.
#[tokio::test]
async fn load_stored_keeps_an_entry_whose_row_cannot_be_read_and_still_starts_one_row_once() {
    let fake = Fake::new();
    let store = fake.root().join("session-host.json");
    write_store(
        &store,
        &BTreeMap::from([
            ("GhostKey".to_owned(), entry(&fake, "SharedAgent", "/w")),
            ("SharedAgent".to_owned(), entry(&fake, "SharedAgent", "/w")),
        ]),
    )
    .unwrap();
    let (sup, logs, _) = supervisor(&fake, &clock(), |o| {
        o.store = Some(store.clone());
        o.records = Some(unreadable_rows());
    });
    let to_start = sup.load_stored().await;
    // Neither entry is dropped for its row: both stay, the second refused only for naming a row already loaded.
    assert_eq!(to_start, ["GhostKey"]);
    assert_eq!(sup.homes().await.unwrap().len(), 1);
    assert_eq!(
        logs.lines(),
        [
            "rpc: GhostKey: its row not read, resumed as stored: db locked".to_owned(),
            format!(
                "rpc: SharedAgent is not resumed: its row is already loaded as SharedAgent ({})",
                fake.session_text()
            ),
        ]
    );
    sup.resume(&to_start).await;
    sup.resume(&["SharedAgent".to_owned()]).await;
    until_argvs(&fake, 1).await;
    assert_eq!(argvs(&fake).len(), 1);
    sup.shutdown().await;
}

#[tokio::test]
async fn a_start_whose_tmpdir_root_is_a_link_is_refused_and_runs_nothing() {
    let fake = Fake::new();
    let elsewhere = fake.root().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::create_dir_all(tmp_root(&fake).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, tmp_root(&fake)).unwrap();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let err = sup.start(&spec(&fake)).await.unwrap_err();
    assert!(
        err.message()
            .contains("is not a directory of overlordd's user"),
        "{}",
        err.message()
    );
    assert_eq!(argvs(&fake).len(), 0);
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[tokio::test]
async fn refuses_a_second_start_while_one_runs_and_a_prompt_on_an_unknown_session() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let err = sup.start(&spec(&fake)).await.unwrap_err();
    assert!(matches!(err, Error::Refused { .. }), "{err:?}");
    assert!(err.message().contains("is still running"), "{err}");
    let err = sup.prompt("Nobody", "hi", None, &[]).await.unwrap_err();
    assert!(err.message().contains("is not running"), "{err}");
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_refused_start_leaves_the_stored_launch_on_the_running_childs_token() {
    let fake = Fake::new();
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let (sup, logs, _) = supervisor(&fake, &clock, |o| o.store = Some(store.clone()));
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    let with_token = |token: &str| {
        let mut s = spec(&fake);
        s.env.insert("OVERLORD_TOKEN".to_owned(), token.to_owned());
        s
    };
    sup.start(&with_token("held")).await.unwrap();
    let err = sup.start(&with_token("refused")).await.unwrap_err();
    assert!(err.message().contains("is still running"), "{err}");
    // The child runs on `held`, and a resume or a restart starts it on the stored launch: the same token.
    let kept = read_store(&store, &logs.log_fn());
    assert_eq!(kept[SESSION].spec.env["OVERLORD_TOKEN"], "held");
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn steers_with_a_prompt_agent_queues_as_steering_and_aborts_a_turn() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    sup.steer(SESSION, "take the left branch", &[])
        .await
        .unwrap();
    sup.abort(SESSION).await.unwrap();
    sup.stop(SESSION).await.unwrap();
    let commands = recorded(&fake);
    assert!(commands.iter().any(|e| e["type"] == "prompt"
        && e["message"] == "take the left branch"
        && e["streamingBehavior"] == "steer"));
    assert!(commands.iter().any(|e| e["type"] == "abort"));
    let err = sup.steer("Nobody", "hi", &[]).await.unwrap_err();
    assert!(err.message().contains("is not running"), "{err}");
    let err = sup.abort("Nobody").await.unwrap_err();
    assert!(err.message().contains("is not running"), "{err}");
}

/// A supervisor whose notices go to `irc`, its child started.
async fn notifying(fake: &Fake, irc: &Arc<RecordingIrc>) -> (Supervisor, Logs, u32) {
    let irc: Arc<dyn Irc> = Arc::<RecordingIrc>::clone(irc);
    let (sup, logs, _) = supervisor(fake, &clock(), |o| o.irc = Some(irc));
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(fake)).await.unwrap();
    let pid = status_of(sup.status(SESSION).await.unwrap()).pid.unwrap();
    (sup, logs, pid)
}

fn prompted(fake: &Fake, text: &str) -> Vec<Value> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "prompt" && e["message"] == text)
        .collect()
}

#[tokio::test]
async fn a_notice_goes_over_irc_to_the_child_s_pid_and_not_as_a_prompt() {
    let fake = Fake::new();
    let irc = Arc::new(RecordingIrc::default());
    let (sup, _, pid) = notifying(&fake, &irc).await;
    sup.notify(SESSION, "[merge] s\nfrom overlord")
        .await
        .unwrap();
    sup.stop(SESSION).await.unwrap();
    assert_eq!(
        *irc.told.lock().unwrap(),
        [(pid, "[merge] s\nfrom overlord".to_owned())]
    );
    assert_eq!(
        prompted(&fake, "[merge] s\nfrom overlord"),
        Vec::<Value>::new()
    );
}

#[tokio::test]
async fn a_notice_irc_refuses_comes_as_a_logged_follow_up_prompt() {
    let fake = Fake::new();
    let irc = Arc::new(RecordingIrc::default());
    irc.answers
        .lock()
        .unwrap()
        .push_back(Err("Refused: at most 20".to_owned()));
    let (sup, logs, _) = notifying(&fake, &irc).await;
    sup.notify(SESSION, "[nudge] s").await.unwrap();
    sup.stop(SESSION).await.unwrap();
    let prompts = prompted(&fake, "[nudge] s");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["streamingBehavior"], "followUp");
    assert!(
        logs.has(&format!(
            "notice to {SESSION} by prompt, not IRC: Refused: at most 20"
        )),
        "{:?}",
        logs.lines()
    );
}

#[tokio::test]
async fn a_notice_never_falls_back_to_a_replacement_child_in_the_same_session() {
    use tokio::sync::{mpsc, oneshot};

    #[derive(Debug)]
    struct DelayedRefusal(mpsc::UnboundedSender<(u32, oneshot::Sender<()>)>);

    impl Irc for DelayedRefusal {
        fn tell<'a>(&'a self, pid: u32, _: &'a str) -> crate::rpc::backend::BoxFuture<'a, ()> {
            Box::pin(async move {
                let (refuse, refused) = oneshot::channel();
                self.0.send((pid, refuse)).unwrap();
                refused.await.unwrap();
                Err(Error::refused("the old child left IRC"))
            })
        }

        fn subagents(&self) -> crate::rpc::backend::BoxFuture<'_, HashMap<u32, usize>> {
            Box::pin(async { Ok(HashMap::new()) })
        }
    }

    let fake = Fake::new();
    let clock = clock();
    let (attempted, mut irc) = mpsc::unbounded_channel();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |o| {
        o.irc = Some(Arc::new(DelayedRefusal(attempted)));
    });
    let bound = Duration::from_secs(10);
    sup.start(&spec(&fake)).await.unwrap();
    let old = pid_of(&sup).await;

    let notice = "[nudge] for the original child";
    let telling = tokio::spawn({
        let sup = sup.clone();
        async move { sup.notify(SESSION, notice).await }
    });
    let (target, refuse) = tokio::time::timeout(bound, irc.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(target, old);

    fake.kill(old, Signal::KILL);
    assert_eq!(
        tokio::time::timeout(bound, exits.next()).await.unwrap(),
        SESSION
    );
    clock.advance(ms(1000));
    // Tick restarts the existing entry after a crash, rather than deleting it and starting a new entry.
    tokio::time::timeout(bound, sup.tick()).await.unwrap();
    assert_ne!(pid_of(&sup).await, old);

    refuse.send(()).unwrap();
    let delivered = tokio::time::timeout(bound, telling).await.unwrap().unwrap();
    let fresh = "the replacement answers its own prompt";
    sup.prompt(SESSION, fresh, Some(StreamingBehavior::FollowUp), &[])
        .await
        .unwrap();
    sup.stop(SESSION).await.unwrap();

    assert_eq!(prompted(&fake, fresh).len(), 1);
    assert!(
        prompted(&fake, notice).is_empty(),
        "the old notice was queued on the replacement child"
    );
    assert!(
        matches!(delivered, Err(Error::Refused { .. })),
        "{delivered:?}"
    );
}

#[tokio::test]
async fn a_notice_to_a_session_not_running_is_refused_and_never_told() {
    let fake = Fake::new();
    let irc = Arc::new(RecordingIrc::default());
    let (sup, _, _) = notifying(&fake, &irc).await;
    let err = sup.notify("Nobody", "hi").await.unwrap_err();
    sup.stop(SESSION).await.unwrap();
    assert!(err.message().contains("is not running"), "{err}");
    assert_eq!(*irc.told.lock().unwrap(), []);
}

#[tokio::test]
async fn a_live_child_counts_the_running_subagents_the_mesh_lists_for_its_pid() {
    let fake = Fake::new();
    let irc = Arc::new(RecordingIrc::default());
    let (sup, _, pid) = notifying(&fake, &irc).await;
    *irc.roster.lock().unwrap() = Some(HashMap::from([(pid, 3), (pid + 1, 9)]));
    let with_mesh = sup.live_agents().await.unwrap();
    *irc.roster.lock().unwrap() = Some(HashMap::new());
    let not_listed_yet = sup.live_agents().await.unwrap();
    *irc.roster.lock().unwrap() = None;
    let no_mesh = sup.live_agents().await.unwrap();
    sup.stop(SESSION).await.unwrap();
    let stopped = sup.live_agents().await.unwrap();
    assert_eq!(with_mesh, BTreeMap::from([(SESSION.to_owned(), Some(3))]));
    assert_eq!(
        not_listed_yet,
        BTreeMap::from([(SESSION.to_owned(), Some(0))])
    );
    assert_eq!(no_mesh, BTreeMap::from([(SESSION.to_owned(), None)]));
    assert_eq!(stopped, BTreeMap::new());
}

/// overlordd's session host is the supervisor behind `OnRuntime`: a notice through it still goes over IRC.
#[tokio::test]
async fn a_notice_through_on_runtime_goes_over_irc() {
    let fake = Fake::new();
    let irc = Arc::new(RecordingIrc::default());
    let (sup, _, pid) = notifying(&fake, &irc).await;
    let rpc: Arc<dyn Backend> = Arc::new(OnRuntime::new(
        Arc::new(sup.clone()),
        tokio::runtime::Handle::current(),
    ));
    rpc.notify(SESSION, "[alert] s").await.unwrap();
    sup.stop(SESSION).await.unwrap();
    assert_eq!(*irc.told.lock().unwrap(), [(pid, "[alert] s".to_owned())]);
}

#[tokio::test]
async fn a_crash_restart_keeps_the_exact_active_model_and_effort_of_a_live_switch() {
    // When the base model takes high effort, joining it to the model would wrongly select its literal sibling.
    for (model, model_id, effort, role) in [
        ("prov/m2", "m2", "high", "default"),
        ("prov/m2:high", "m2:high", "auto", "smol"),
    ] {
        let fake = Fake::new().with_picker(&json!({
            "prov/m2": ["high"],
            "prov/m2:high": ["auto"],
        }));
        let clock = clock();
        let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
        sup.start(&spec(&fake)).await.unwrap();
        let pid = pid_of(&sup).await;
        let applied = sup
            .set_model(SESSION, model, Some(effort), Some(role))
            .await
            .unwrap();
        assert_eq!(applied.model, model);
        assert_eq!(applied.thinking.as_deref(), Some(effort));
        assert_eq!(pid_of(&sup).await, pid);
        let commands = recorded(&fake);
        let sent: Vec<_> = commands
            .iter()
            .filter(|e| matches!(e["type"].as_str(), Some("set_model" | "set_thinking_level")))
            .collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["type"], "set_model");
        assert_eq!(sent[0]["provider"], "prov");
        assert_eq!(sent[0]["modelId"], model_id);
        assert_eq!(sent[0]["thinkingLevel"], effort);
        assert_eq!(sent[0]["role"], role);
        fake.kill(pid, Signal::KILL);
        exits.next().await;
        clock.advance(ms(1000));
        sup.tick().await;
        let restarted = argvs(&fake).pop().unwrap();
        assert!(
            restarted
                .windows(4)
                .any(|args| args == ["--model", model, "--thinking", effort]),
            "{restarted:?}"
        );
        sup.stop(SESSION).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_ticks_do_not_discover_the_same_restart_twice() {
    let fake = Fake::new().with_picker(&json!({ "prov/m2:high": ["high"] }));
    let clock = clock();
    let armed = Arc::new(AtomicBool::new(false));
    let discoveries = Arc::new(AtomicUsize::new(0));
    let reached = Arc::new(Notify::new());
    let (release, gate) = std::sync::mpsc::channel();
    let gate = Mutex::new(gate);
    let records: SessionRecords = {
        let armed = Arc::clone(&armed);
        let discoveries = Arc::clone(&discoveries);
        let reached = Arc::clone(&reached);
        Arc::new(move |_| {
            if armed.load(Ordering::Acquire) && discoveries.fetch_add(1, Ordering::Relaxed) == 0 {
                reached.notify_one();
                gate.lock().unwrap().recv().unwrap();
            }
            Ok(None)
        })
    };
    let (sup, _, mut exits) = supervisor(&fake, &clock, |options| options.records = Some(records));
    sup.start(&spec(&fake)).await.unwrap();
    sup.set_model(SESSION, "prov/m2:high", Some("high"), None)
        .await
        .unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    armed.store(true, Ordering::Release);
    let first = tokio::spawn({
        let sup = sup.clone();
        async move { sup.tick().await }
    });
    reached.notified().await;
    sup.tick().await;
    let overlaps = discoveries.load(Ordering::Relaxed);
    release.send(()).unwrap();
    first.await.unwrap();

    assert_eq!(overlaps, 1);
    assert_eq!(argvs(&fake).len(), 2);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn manual_exact_start_checks_the_destination_picker_without_replacing_the_previous_spec() {
    let literal = "prov/m2:high";
    let fake = Fake::new().with_picker(&json!({ "prov/m2": ["high"] }));
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |options| {
        options.store = Some(store.clone());
    });
    let mut launch = spec(&fake);
    sup.start(&launch).await.unwrap();
    let prior = read_store(&store, &logs.log_fn())[SESSION].spec.clone();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;

    launch.model = Some(literal.to_owned());
    launch.model_exact = true;
    let refused = sup.start(&launch).await.unwrap_err();
    assert!(refused.message().contains(literal));
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert_eq!(status.failed, None);
    assert_eq!(argvs(&fake).len(), 1);
    assert_eq!(read_store(&store, &logs.log_fn())[SESSION].spec, prior);

    clock.advance(ms(1000));
    sup.tick().await;
    assert!(sup.status(SESSION).await.unwrap().status.unwrap().ready);
    assert_eq!(argvs(&fake).len(), 2);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn an_exact_start_stops_a_child_that_resolved_a_different_model_before_continuing() {
    let literal = "prov/m2:high";
    let fake = Fake::new()
        .with_picker(&json!({ "prov/m2": ["high"], "prov/m2:high": [] }))
        .with("FAKE_AGENT_LAUNCH_MODEL", "prov/m2")
        .with("FAKE_AGENT_SETTLED", "false");
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    let mut launch = spec(&fake);
    launch.restore = Some(fake.session_text());
    launch.model = Some(literal.to_owned());
    launch.model_exact = true;
    let refused = sup.start(&launch).await.unwrap_err();
    assert!(refused.message().contains("OMP started on"));
    assert!(refused.message().contains(literal));
    exits.next().await;
    clock.advance(ms(60_000));
    sup.tick().await;

    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert!(status.failed.unwrap().contains(literal));
    assert_eq!(argvs(&fake).len(), 1);
    assert!(
        !recorded(&fake)
            .iter()
            .any(|frame| matches!(frame["type"].as_str(), Some("resume" | "prompt")))
    );
}

#[tokio::test]
async fn a_removed_literal_live_selection_does_not_launch_as_a_base_with_effort() {
    let literal = "prov/m2:high";
    let fake = Fake::new().with_picker(&json!({ "prov/m2": ["high"], "prov/m2:high": [] }));
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let (before, logs, mut exits) = supervisor(&fake, &clock, |options| {
        options.store = Some(store.clone());
    });
    before.start(&spec(&fake)).await.unwrap();
    let selected = before
        .set_model(SESSION, literal, Some("inherit"), None)
        .await
        .unwrap();
    assert_eq!(selected.thinking, None);

    fake.set_picker(&json!({ "prov/m2": ["high"] }));
    fake.kill(pid_of(&before).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    before.tick().await;
    clock.advance(ms(600_000));
    before.tick().await;
    let status = before.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    let unavailable = status.failed.unwrap();
    assert!(unavailable.contains("saved model choice unavailable"));
    assert!(unavailable.contains(literal));
    assert_eq!(
        logs.lines()
            .iter()
            .filter(|line| line.contains("saved model choice unavailable"))
            .count(),
        1,
    );
    let saved = read_store(&store, &logs.log_fn())[SESSION].spec.clone();
    assert_eq!(saved.model.as_deref(), Some(literal));
    assert_eq!(saved.thinking, None);
    before.shutdown().await;

    let (after, logs, _) = supervisor(&fake, &clock, |options| {
        options.store = Some(store.clone());
    });
    let to_start = after.load_stored().await;
    assert_eq!(to_start, [SESSION]);
    after.resume(&to_start).await;
    let status = after.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert_eq!(status.failed.as_deref(), Some(unavailable.as_str()));
    assert_eq!(argvs(&fake).len(), 1);
    assert_eq!(read_store(&store, &logs.log_fn())[SESSION].spec, saved);
}

#[tokio::test]
async fn an_effort_only_switch_restores_the_saved_effort_only_if_the_child_confirms_it() {
    for (legacy, level, effective, restored) in [
        (false, "auto", Some("medium"), Some("auto")),
        (true, "high", Some("high"), Some("high")),
        (false, "inherit", None, None),
    ] {
        let fake = Fake::new().with_picker(&json!({
            "openai-codex/gpt-6.1-terra:high": ["auto", "high", "low"],
        }));
        let clock = clock();
        let (sup, _, mut exits) = supervisor(&fake, &clock, |o| {
            if legacy {
                o.env = o.env.clone().with("FAKE_AGENT_LEGACY_THINKING", "1");
            }
        });
        sup.start(&spec(&fake)).await.unwrap();
        let pid = pid_of(&sup).await;
        let model = "openai-codex/gpt-6.1-terra:high";
        sup.set_model(SESSION, model, Some("low"), None)
            .await
            .unwrap();
        let state = sup
            .command(
                SESSION,
                &AgentCommand::SetThinkingLevel {
                    level: level.to_owned(),
                },
            )
            .await
            .unwrap();
        assert_eq!(state["thinkingLevel"].as_str(), effective, "{level}");
        assert_eq!(pid_of(&sup).await, pid);

        fake.kill(pid, Signal::KILL);
        exits.next().await;
        clock.advance(ms(1000));
        sup.tick().await;
        let restarted = argvs(&fake).pop().unwrap();
        let after = |flag| {
            restarted
                .windows(2)
                .find(|args| args[0] == flag)
                .map(|args| args[1].as_str())
        };
        assert_eq!(after("--model"), Some(model), "{level}");
        assert_eq!(after("--thinking"), restored, "{level}");
        if legacy {
            // Effective `high` is not proof of configured `high`.
            exits.next().await;
            let status = sup.status(SESSION).await.unwrap().status.unwrap();
            assert!(!status.running);
            assert!(
                status
                    .failed
                    .unwrap()
                    .contains("unreported configured effort")
            );
        } else {
            sup.stop(SESSION).await.unwrap();
        }
    }
}

#[tokio::test]
async fn switches_without_a_thinking_level_and_refuses_a_bare_id_or_a_session_with_no_child() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    sup.set_model(SESSION, "prov/m3", None, None).await.unwrap();
    let err = sup.set_model(SESSION, "m3", None, None).await.unwrap_err();
    assert_eq!(
        err.message(),
        format!("rpc {SESSION}: \"m3\" is not a provider/id")
    );
    let err = sup
        .set_model("Nobody", "prov/m3", None, None)
        .await
        .unwrap_err();
    assert!(err.message().contains("is not running"), "{err}");
    sup.stop(SESSION).await.unwrap();
    let commands = recorded(&fake);
    assert_eq!(
        commands.iter().filter(|e| e["type"] == "set_model").count(),
        1
    );
    let switch = commands.iter().find(|e| e["type"] == "set_model").unwrap();
    assert!(switch.get("thinkingLevel").is_none());
    assert!(switch.get("role").is_none());
    assert!(!commands.iter().any(|e| e["type"] == "set_thinking_level"));
}

#[tokio::test]
async fn an_acknowledged_switch_with_unreadable_state_is_not_a_known_refusal() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let failure = sup
        .set_model(SESSION, "prov/ ", Some("high"), None)
        .await
        .unwrap_err();
    assert!(matches!(failure, overlord_core::Error::Unanswered(_)));
    let state = sup.command(SESSION, &AgentCommand::GetState).await.unwrap();
    assert_eq!(state["model"]["id"], " ");
    sup.stop(SESSION).await.unwrap();
}

// asks

/// A started child that raises `dialog` on its first prompt, with an ask sink answering `answer`.
async fn asking(
    fake: &Fake,
    clock: &FakeClock,
    dialog: &str,
    answer: AskAnswer,
) -> (
    Supervisor,
    Logs,
    support::Exits,
    std::sync::Arc<Asks>,
    tokio::sync::mpsc::UnboundedReceiver<overlord_node_proto::session::Ask>,
) {
    let (asks, raised) = Asks::new(answer);
    let sink = std::sync::Arc::clone(&asks);
    let (sup, logs, exits) = supervisor(fake, clock, |o| {
        o.env = o.env.clone().with("FAKE_AGENT_DIALOG", dialog);
        o.asks = Some(sink);
    });
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(fake)).await.unwrap();
    sup.prompt(SESSION, "go", None, &[]).await.unwrap();
    (sup, logs, exits, asks, raised)
}

#[tokio::test]
async fn hands_a_form_to_the_ask_sink_and_an_answer_goes_back_to_that_child() {
    let fake = Fake::new();
    let (sup, _, _, _, mut raised) = asking(
        &fake,
        &clock(),
        "form:<form><input name=a></form>",
        AskAnswer::Keep,
    )
    .await;
    let ask = raised.recv().await.unwrap();
    assert_eq!(ask.session, SESSION);
    assert_eq!(ask.html, "<form><input name=a></form>");
    assert_eq!(ask.request, "ui-1");
    let err = sup
        .answer(SESSION, ask.pid + 1, "ui-1", &AskReply::Cancelled)
        .await
        .unwrap_err();
    assert!(err.message().contains("gone"), "{err}");
    let data = json!({ "a": "yes" }).as_object().unwrap().clone();
    sup.answer(SESSION, ask.pid, "ui-1", &AskReply::Data(data))
        .await
        .unwrap();
    let answered = until_logged(&sup, SESSION, &fake, |e| {
        e["type"] == "extension_ui_response" && e["id"] == "ui-1"
    })
    .await;
    assert_eq!(answered["data"], json!({ "a": "yes" }));
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn reports_a_child_asking_while_it_holds_a_form_and_not_once_the_form_is_answered() {
    let fake = Fake::new();
    let (sup, _, _, _, mut raised) =
        asking(&fake, &clock(), "form:<form></form>", AskAnswer::Keep).await;
    let ask = raised.recv().await.unwrap();
    assert!(status_of(sup.status(SESSION).await.unwrap()).asking);
    sup.answer(SESSION, ask.pid, &ask.request, &AskReply::Cancelled)
        .await
        .unwrap();
    assert!(!status_of(sup.status(SESSION).await.unwrap()).asking);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn forgets_a_crashed_child_s_forms_its_restart_is_not_asking() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits, _, mut raised) =
        asking(&fake, &clock, "form:<form></form>", AskAnswer::Keep).await;
    let ask = raised.recv().await.unwrap();
    assert!(status_of(sup.status(SESSION).await.unwrap()).asking);
    fake.kill(ask.pid, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    sup.tick().await;
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert!(!status.asking && status.running);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn cancels_a_form_nobody_can_store_and_any_other_dialog_at_once() {
    let fake = Fake::new();
    let (sup, logs, _, _, _) = asking(
        &fake,
        &clock(),
        "form:<form></form>",
        AskAnswer::Fail("db locked".to_owned()),
    )
    .await;
    let cancel = until_logged(&sup, SESSION, &fake, |e| {
        e["type"] == "extension_ui_response"
    })
    .await;
    assert_eq!(cancel["cancelled"], true);
    assert_eq!(cancel["id"], "ui-1");
    assert!(logs.has(&format!(
        "rpc: {SESSION} form not kept, cancelled: db locked"
    )));
    sup.stop(SESSION).await.unwrap();
    std::fs::remove_file(&fake.log).unwrap();
    let (confirm, _, _, _, mut raised) = asking(&fake, &clock(), "confirm", AskAnswer::Keep).await;
    let cancel = until_logged(&confirm, SESSION, &fake, |e| {
        e["type"] == "extension_ui_response"
    })
    .await;
    assert_eq!(cancel["cancelled"], true);
    assert_eq!(cancel["id"], "ui-1");
    assert!(raised.try_recv().is_err());
    confirm.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn cancels_a_refused_form_at_once_then_steers_the_child_with_the_refusal() {
    let fake = Fake::new();
    let (sup, _, _, _, _) = asking(
        &fake,
        &clock(),
        "form:<form></form>",
        AskAnswer::Refuse("mail the lead".to_owned()),
    )
    .await;
    let cancel = until_logged(&sup, SESSION, &fake, |e| {
        e["type"] == "extension_ui_response"
    })
    .await;
    assert_eq!(cancel["cancelled"], true);
    assert_eq!(cancel["id"], "ui-1");
    let steer = until_logged(&sup, SESSION, &fake, |e| e["message"] == "mail the lead").await;
    assert_eq!(steer["streamingBehavior"], "steer");
    assert_eq!(steer["type"], "prompt");
    assert!(!status_of(sup.status(SESSION).await.unwrap()).asking);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn tells_whoever_stores_asks_that_a_child_s_are_gone_when_it_exits() {
    let fake = Fake::new();
    let (sup, _, mut exits, asks, mut raised) =
        asking(&fake, &clock(), "form:<form></form>", AskAnswer::Keep).await;
    let ask = raised.recv().await.unwrap();
    sup.stop(SESSION).await.unwrap();
    exits.next().await;
    assert_eq!(
        *asks.gone.lock().unwrap(),
        [Some((SESSION.to_owned(), ask.pid))]
    );
}

// fresh session

#[tokio::test]
async fn moves_a_settled_child_to_a_new_session_in_place_naming_the_old_one_its_parent() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let pid = status_of(sup.status(SESSION).await.unwrap()).pid;
    let fresh = sup.fresh_session(SESSION).await.unwrap();
    assert_eq!(fresh, format!("{}.fresh", fake.session_text()));
    let status = status_of(sup.status(SESSION).await.unwrap());
    assert_eq!(status.session, Some(fresh));
    assert_eq!(status.pid, pid);
    assert!(
        recorded(&fake)
            .iter()
            .any(|e| e["type"] == "new_session" && e["parentSession"] == fake.session_text())
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_crash_restart_after_a_new_conversation_resumes_the_new_session_file() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let fresh = sup.fresh_session(SESSION).await.unwrap();
    // The agent writes a new session file with its first message; a restart resumes only a file that exists.
    std::fs::copy(fake.session_text(), &fresh).unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    sup.tick().await;
    let restarted = argvs(&fake).pop().unwrap();
    let at = restarted.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(restarted[at + 1], fresh);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn refuses_a_child_mid_turn_and_one_whose_session_vetoes_the_switch_keeping_its_session() {
    let fake = Fake::new();
    let (busy, _, _) = supervisor(&fake, &clock(), |o| {
        o.env = o.env.clone().with("FAKE_AGENT_SETTLED", "false");
    });
    busy.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    busy.start(&spec(&fake)).await.unwrap();
    let err = busy.fresh_session(SESSION).await.unwrap_err();
    assert_eq!(err.message(), format!("rpc {SESSION}: mid-turn"));
    assert!(!recorded(&fake).iter().any(|e| e["type"] == "new_session"));
    busy.stop(SESSION).await.unwrap();
    let (vetoing, _, _) = supervisor(&fake, &clock(), |o| {
        o.env = o.env.clone().with("FAKE_AGENT_VETO_NEW", "1");
    });
    vetoing
        .home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    vetoing.start(&spec(&fake)).await.unwrap();
    let err = vetoing.fresh_session(SESSION).await.unwrap_err();
    assert!(err.message().contains("refused the switch"), "{err}");
    assert_eq!(
        status_of(vetoing.status(SESSION).await.unwrap()).session,
        Some(fake.session_text())
    );
    vetoing.stop(SESSION).await.unwrap();
    let err = vetoing.fresh_session("Nobody").await.unwrap_err();
    assert!(err.message().contains("is not running"), "{err}");
}

// move session (new)

#[tokio::test]
async fn moves_a_settled_child_into_a_directory_confirmed_by_its_cwd_and_refuses_one_that_does_not_take()
 {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let dir = fake.root().join("wt");
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    assert_eq!(sup.move_session(SESSION, &dir).await.unwrap(), dir);
    assert_eq!(
        status_of(sup.status(SESSION).await.unwrap()).cwd,
        Some(dir.clone())
    );
    let sent = recorded(&fake);
    let at = |want: &dyn Fn(&Value) -> bool| sent.iter().position(want).unwrap();
    let moved = at(&|e| e["type"] == "prompt" && e["message"] == format!("/move {dir}"));
    let read = at(&|e| e["type"] == "bash" && e["excludeFromContext"] == true);
    assert!(moved < read);
    let gone = fake.root().join("gone").to_string_lossy().into_owned();
    let err = sup.move_session(SESSION, &gone).await.unwrap_err();
    assert!(err.message().contains("did not take"), "{err}");
    assert_eq!(status_of(sup.status(SESSION).await.unwrap()).cwd, Some(dir));
    sup.stop(SESSION).await.unwrap();
    let (busy, _, _) = supervisor(&fake, &clock(), |o| {
        o.env = o.env.clone().with("FAKE_AGENT_SETTLED", "false");
    });
    busy.start(&spec(&fake)).await.unwrap();
    let err = busy.move_session(SESSION, &gone).await.unwrap_err();
    assert_eq!(err.message(), format!("rpc {SESSION}: mid-turn"));
    busy.stop(SESSION).await.unwrap();
}

// the quiet point (new)

#[tokio::test]
async fn owner_review_delivers_one_native_completion_after_lookup_and_save_failures() {
    let fake = Fake::new();
    let cache = fake.root().join("review.json");
    let fake = fake
        .with("FAKE_AGENT_OWNER_REVIEW_CACHE", cache.to_string_lossy())
        .with("FAKE_AGENT_DROP_REVIEW_LOOKUP", "1");
    let clock = clock();
    let (sup, logs, _) = supervisor(&fake, &clock, |opts| {
        opts.hibernate_after = Some(Duration::from_secs(60));
    });
    let (tx, mut receipts) = tokio::sync::mpsc::unbounded_channel();
    let (admit_tx, mut admissions) = tokio::sync::mpsc::unbounded_channel();
    let fail_save = AtomicBool::new(true);
    let fail_admit = AtomicBool::new(true);
    sup.set_review_sink(
        ReviewSink::new(move |_, _, receipt, _| {
            if fail_save.swap(false, Ordering::Relaxed) {
                return Err(Error::internal("test store temporarily busy"));
            }
            tx.send(receipt.clone()).map_err(Error::internal)
        })
        .with_admission(move |_, _, run_id, _| {
            admit_tx.send(run_id.to_owned()).map_err(Error::internal)?;
            if fail_admit.swap(false, Ordering::Relaxed) {
                return Err(Error::internal("test admission store temporarily busy"));
            }
            Ok(())
        }),
    )
    .unwrap();
    let mut launch = spec(&fake);
    launch.env.insert("OVERLORD_SESSION".into(), SESSION.into());
    launch.env.insert("OVERLORD_KEY".into(), "/project".into());
    sup.start(&launch).await.unwrap();
    let pid = pid_of(&sup).await;

    let request = OwnerReviewRequest {
        workspace: "/project".to_owned(),
        repository: "owner/repo".to_owned(),
        pull_request: 5,
        method: OwnerReviewMethod::OmpReview,
        slot_no: 1,
        head: "a".repeat(40),
        merge_base: "b".repeat(40),
        incarnation: 2,
        epoch: 3,
    };
    let expired = sup
        .node_owner_review(SESSION, &request, "expired-run", 1_800_000_000_000)
        .await
        .unwrap_err();
    assert!(matches!(expired, Error::Refused { .. }));
    assert!(expired.message().contains("expired before dispatch"));

    let unsupported = OwnerReviewRequest {
        method: OwnerReviewMethod::OcrDelegate,
        ..request.clone()
    };
    let refused = sup.owner_review(SESSION, &unsupported).await.unwrap_err();
    assert!(
        refused
            .message()
            .contains("managed OCR delegate is unavailable")
    );

    let wrong_workspace = OwnerReviewRequest {
        workspace: "/another-project".to_owned(),
        ..request.clone()
    };
    let refused = sup
        .owner_review(SESSION, &wrong_workspace)
        .await
        .unwrap_err();
    assert!(matches!(refused, Error::Refused { .. }));
    assert!(refused.message().contains("not the managed owner session"));

    let refused = sup.owner_review(SESSION, &request).await.unwrap_err();
    assert_eq!(refused.message(), "test admission store temporarily busy");
    let failed_run = admissions.try_recv().unwrap();

    let run_id = sup.owner_review(SESSION, &request).await.unwrap();
    assert_ne!(failed_run, run_id);
    assert_eq!(admissions.try_recv().unwrap(), run_id);
    let overlap = sup.owner_review(SESSION, &request).await.unwrap_err();
    assert!(matches!(overlap, Error::Refused { .. }));
    assert!(overlap.message().contains("already admitted"));
    clock.advance(Duration::from_secs(60));
    assert!(
        sup.hibernate_idle().await.is_empty(),
        "the native admission must keep its child awake"
    );
    let mut cached = json!({
        "type": "owner_review_receipt",
        "version": 1,
        "runId": run_id,
        "sessionId": "fake",
        "method": "omp-review",
        "repository": request.repository,
        "pullRequest": request.pull_request,
        "head": request.head,
        "mergeBase": request.merge_base,
        "startedAt": "2026-12-23T09:00:00.000Z",
        "completedAt": "2026-12-23T09:01:00.000Z",
        "verdict": "findings",
        "openFindings": 1,
        "summary": "The native review found a regression.",
    });
    let mut forged = cached.clone();
    forged["verdict"] = json!("clean");
    forged["openFindings"] = json!(0);
    std::fs::write(&cache, cached.to_string()).unwrap();

    fake.processes.emit(pid, &forged);
    until_logged(&sup, SESSION, &fake, |command| {
        command["type"] == "take_owner_review_receipt"
    })
    .await;
    clock.advance(Duration::from_secs(30));
    logs.until(&format!(
        "rpc {SESSION}: retrying owner review receipt delivery: test store temporarily busy"
    ))
    .await;
    assert!(
        sup.hibernate_idle().await.is_empty(),
        "the retained receipt must keep its child awake"
    );
    std::fs::remove_file(&cache).unwrap();
    clock.advance(ms(1_000));
    let received = tokio::time::timeout(ms(2_000), receipts.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received.run_id, run_id);
    assert_eq!(received.verdict, OwnerReviewVerdict::Findings);
    assert_eq!(received.open_findings, 1);
    let commands = recorded(&fake);
    let native: Vec<_> = commands
        .iter()
        .filter(|command| command["type"] == "owner_review")
        .map(|command| (&command["runId"], &command["expiresAtMs"]))
        .collect();
    assert_eq!(native, [(&json!(run_id), &json!(1_800_000_030_000_u64))]);
    assert_eq!(
        commands
            .iter()
            .filter(|command| command["type"] == "take_owner_review_receipt")
            .count(),
        2,
        "retry the native lookup, never the review"
    );

    // A tighter remote envelope is passed unchanged to OMP.
    let deadline = Duration::try_from_secs_f64(clock.now()).unwrap() + Duration::from_secs(1);
    let deadline = u64::try_from(deadline.as_millis()).unwrap();
    let next = sup
        .node_owner_review(SESSION, &request, "next", deadline)
        .await
        .unwrap();
    let remote = until_logged(&sup, SESSION, &fake, |command| {
        command["type"] == "owner_review" && command["runId"] == next
    })
    .await;
    assert_eq!(remote["expiresAtMs"], deadline);
    assert!(
        matches!(
            admissions.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ),
        "an invalid, overlapping, or centrally admitted start must not register locally"
    );

    // A genuine cached object from a different OMP conversation is not an owner review here.
    cached["runId"] = json!(next);
    cached["sessionId"] = json!("other-conversation");
    std::fs::write(&cache, cached.to_string()).unwrap();
    fake.processes.emit(pid, &cached);
    logs.until(&format!(
        "rpc {SESSION}: owner review receipt not accepted: native owner review receipt does not match its admission"
    ))
    .await;
    assert!(matches!(
        receipts.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    clock.advance(Duration::from_secs(60));
    assert_eq!(
        sup.hibernate_idle().await,
        [SESSION],
        "settled review reads no longer keep the child awake"
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn the_handshake_filter_keeps_the_quiet_events() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    sup.stop(SESSION).await.unwrap();
    assert_eq!(
        support::filters(&fake).first(),
        Some(&json!({ "events": QUIET_EVENTS }))
    );
}

/// A script whose prompt runs one `bash` call held until `release` exists.
fn held(release: &Path) -> Script {
    let mut script = Script::new(vec![Turn {
        user: "u".to_owned(),
        messages: vec![Assistant {
            blocks: vec![Block {
                kind: BlockKind::Text,
                text: "on it".to_owned(),
            }],
            tools: vec![Tool {
                name: "bash".to_owned(),
                args: json!({ "command": "true" }).as_object().unwrap().clone(),
                result: "ok".to_owned(),
                release: Some(release.to_path_buf()),
                untyped_end: false,
            }],
        }],
    }]);
    script.on = On::Prompt;
    script.every_ms = 0;
    script
}

/// Frames of `stream` up to the first `tool_execution_start`: its `toolCallId`.
async fn started_call(stream: &mut WatchStream) -> String {
    loop {
        match stream.next().await.unwrap() {
            WatchFrame::Event { event, .. } if event["type"] == "tool_execution_start" => {
                return event["toolCallId"].as_str().unwrap().to_owned();
            }
            WatchFrame::Reset { reason } => panic!("reset: {reason}"),
            _ => {}
        }
    }
}

/// A started session running the held script, watched, prompted, its call started: the stream and the call id.
async fn mid_call(fake: &Fake, sup: &Supervisor) -> (WatchStream, String) {
    sup.start(&spec(fake)).await.unwrap();
    let mut stream = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "go", None, &[]).await.unwrap();
    let call = started_call(&mut stream).await;
    (stream, call)
}

#[tokio::test]
async fn quiet_waits_for_a_running_call_and_returns_when_it_ends() {
    let fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held(&release));
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    let (_stream, call) = mid_call(&fake, &sup).await;
    assert_eq!(sup.running_calls(), [(SESSION.to_owned(), call)]);
    let before = clock.sleepers();
    let waiting = tokio::spawn({
        let sup = sup.clone();
        async move { sup.wait_quiet(QUIET_BOUND).await }
    });
    sleepers_above(&clock, before).await;
    assert!(!waiting.is_finished());
    std::fs::write(&release, "").unwrap();
    let quiet = waiting.await.unwrap();
    assert_eq!(quiet.cut, []);
    assert_eq!(quiet.waited, Duration::ZERO);
    assert_eq!(sup.running_calls(), []);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_tool_end_the_schema_check_only_relays_still_makes_the_hung_pass_due() {
    let fake = Fake::new();
    let release = fake.release("release");
    let second = fake.release("second");
    let mut script = held(&release);
    let tools = &mut script.turns[0].messages[0].tools;
    tools[0].untyped_end = true;
    let mut held_after = tools[0].clone();
    held_after.untyped_end = false;
    held_after.release = Some(second.clone());
    tools.push(held_after);
    fake.script(&script);
    let events = crate::daemon::events::DaemonEvents::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |o| o.events = Some(events.clone()));
    let (mut stream, first) = mid_call(&fake, &sup).await;
    events.take_passes();
    std::fs::write(&release, "").unwrap();
    // The second call holds the turn open, so no `session_settled` (which also makes Hung due) can arrive; frames are
    // handled in order, so the first call's end was handled before the second call's start is seen.
    assert_ne!(started_call(&mut stream).await, first);
    assert!(
        events
            .due_passes()
            .contains(&crate::daemon::boot::PassName::Hung),
        "{:?}",
        events.due_passes()
    );
    std::fs::write(&second, "").unwrap();
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn quiet_gives_up_at_the_bound_naming_the_cut_calls() {
    let fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held(&release));
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    let (_stream, call) = mid_call(&fake, &sup).await;
    let before = clock.sleepers();
    let waiting = tokio::spawn({
        let sup = sup.clone();
        async move { sup.wait_quiet(QUIET_BOUND).await }
    });
    sleepers_above(&clock, before).await;
    clock.advance(QUIET_BOUND);
    let quiet = waiting.await.unwrap();
    assert_eq!(quiet.cut, [(SESSION.to_owned(), call)]);
    assert_eq!(quiet.waited, QUIET_BOUND);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn quiesce_waits_for_the_running_call_then_stops_the_child_keeping_it_and_refuses_a_start() {
    let fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held(&release));
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let (sup, logs, _) = supervisor(&fake, &clock, |o| o.store = Some(store.clone()));
    let (_stream, _call) = mid_call(&fake, &sup).await;
    let before = clock.sleepers();
    let quiescing = tokio::spawn({
        let sup = sup.clone();
        async move { sup.quiesce(QUIET_BOUND).await }
    });
    sleepers_above(&clock, before).await;
    assert!(!quiescing.is_finished());
    assert!(logs.has("overlordd: an upgrade's restart: waiting for a quiet point (at most 900 s)"));
    std::fs::write(&release, "").unwrap();
    let quiet = quiescing.await.unwrap();
    assert_eq!(quiet.cut, []);
    assert!(
        logs.lines()
            .iter()
            .any(|l| l.starts_with("overlordd: quiet after ")
                && l.ends_with(" s: stopping the sessions")),
        "{:?}",
        logs.lines()
    );
    assert!(
        !sup.status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    let kept = read_store(&store, &logs.log_fn());
    assert_eq!(
        kept[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    let refused = sup.start(&spec(&fake)).await.unwrap_err();
    assert_eq!(
        refused.message(),
        format!("rpc {SESSION}: overlordd is stopping its sessions to restart")
    );
}

#[tokio::test]
async fn a_restart_asked_resolves_the_daemons_wait_and_asking_twice_is_one_restart() {
    let fake = Fake::new();
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    let waiting = tokio::spawn({
        let sup = sup.clone();
        async move { sup.restart_requested().await }
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    sup.request_restart().unwrap();
    sup.request_restart().unwrap();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(logs.has("overlordd: restart asked: stopping"));
}

#[tokio::test]
async fn a_restart_is_refused_once_an_upgrades_stop_ran() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.quiesce(QUIET_BOUND).await;
    assert_eq!(
        sup.request_restart().unwrap_err().message(),
        "an upgrade already stopped the sessions and restarts overlord itself"
    );
}

#[tokio::test]
async fn a_call_blocked_on_a_form_does_not_hold_the_quiet_point() {
    let fake = Fake::new().with("FAKE_AGENT_DIALOG", "form:<form></form>");
    let release = fake.release("release");
    fake.script(&held(&release));
    let (asks, mut raised) = Asks::new(AskAnswer::Keep);
    let (sup, _, _) = supervisor(&fake, &clock(), |o| o.asks = Some(asks));
    let (_stream, call) = mid_call(&fake, &sup).await;
    let ask = raised.recv().await.unwrap();
    assert!(status_of(sup.status(SESSION).await.unwrap()).asking);
    assert_eq!(sup.running_calls(), []);
    sup.answer(SESSION, ask.pid, &ask.request, &AskReply::Cancelled)
        .await
        .unwrap();
    assert_eq!(sup.running_calls(), [(SESSION.to_owned(), call)]);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn an_exit_clears_the_running_calls() {
    let fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held(&release));
    let (sup, _, mut exits) = supervisor(&fake, &clock(), |_| {});
    let (_stream, call) = mid_call(&fake, &sup).await;
    assert_eq!(sup.running_calls(), [(SESSION.to_owned(), call)]);
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    assert_eq!(sup.running_calls(), []);
}

/// A verb runs on a runtime of its own that ends with it: a child started from there through `OnRuntime` still answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_started_from_a_runtime_that_ended_keeps_answering_through_on_runtime() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    let rpc: Arc<dyn Backend> = Arc::new(OnRuntime::new(
        Arc::new(sup.clone()),
        tokio::runtime::Handle::current(),
    ));
    let started = std::thread::spawn({
        let rpc = Arc::clone(&rpc);
        let spec = spec(&fake);
        move || {
            let verb = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            verb.block_on(rpc.start(&spec))
        }
    })
    .join()
    .unwrap();
    started.unwrap();
    let mut stream = rpc.watch(SESSION, None).await.unwrap();
    rpc.prompt(SESSION, "hello", None, &[]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match stream.next().await.expect("the stream ended first") {
                WatchFrame::Event { event, .. } if event["type"] == "session_settled" => return,
                WatchFrame::Reset { reason } => panic!("reset: {reason}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the child's turn never settled: its reader died with the verb's runtime");
    drop(stream);
    sup.stop(SESSION).await.unwrap();
}
/// The workspace the `sessions`-row cases read, and the worker they name.
const KEY: &str = "/test/workspace";

/// A db holding `KEY` (main `Lead`) with `name` recorded as a worker.
fn workspace_db(name: &str) -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name,
            pane: Some(name),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    db
}

/// `spec` naming its workspace session: what `records_on` reads to find the row.
fn recorded_spec(fake: &Fake, key: &str, session: &str) -> overlord_node_proto::session::SpawnSpec {
    let mut spec = spec(fake);
    spec.env.insert("OVERLORD_KEY".to_owned(), key.to_owned());
    spec.env
        .insert("OVERLORD_SESSION".to_owned(), session.to_owned());
    spec
}

/// The row of `session` in `KEY` is deleted, as a rename in place or a `session retire` leaves it.
fn delete_row(db: &Arc<Mutex<Db>>, session: &str) {
    db.lock()
        .unwrap()
        .conn()
        .execute(
            "DELETE FROM sessions WHERE workspace=? AND name=?",
            rusqlite::params![KEY, session],
        )
        .unwrap();
}

/// The line `logs` holds containing `what`, once it is there.
async fn line_with(logs: &Logs, what: &str) -> String {
    for _ in 0..2000 {
        if let Some(line) = logs.lines().into_iter().find(|l| l.contains(what)) {
            return line;
        }
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("no line with {what:?}: {:?}", logs.lines());
}

/// A session whose `sessions` row is gone is not resumed: `load_stored` drops its entry (and its temp directory)
/// with one line naming it and why, and no child starts.
#[tokio::test]
async fn a_stored_session_whose_row_is_gone_is_not_resumed_and_its_entry_leaves_the_store() {
    let fake = Fake::new();
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let db = Arc::new(Mutex::new(workspace_db(SESSION)));
    let records = records_on(Arc::clone(&db));
    let (sup, logs, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&recorded_spec(&fake, KEY, SESSION))
        .await
        .unwrap();
    let tmpdir = tmpdir_of(&fake, 0);
    assert!(tmpdir.is_dir());
    sup.shutdown().await;
    assert!(read_store(&store, &logs.log_fn()).contains_key(SESSION));

    // The row is deleted while the session is stopped (a rename in place, a `session retire`).
    delete_row(&db, SESSION);
    let (next, next_logs, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    let to_start = next.load_stored().await;
    assert!(to_start.is_empty(), "{to_start:?}");
    next.resume(&to_start).await;
    assert_eq!(argvs(&fake).len(), 1, "only the first start ran a child");
    assert!(!tmpdir.exists(), "its temp directory goes with its entry");
    assert!(
        !read_store(&store, &next_logs.log_fn()).contains_key(SESSION),
        "its entry left the store"
    );
    let line = line_with(
        &next_logs,
        &format!("rpc: {SESSION} not resumed: in workspace {KEY}, "),
    )
    .await;
    assert!(
        line.contains("has no sessions row for it")
            && line.ends_with(&format!("session file {}", fake.session_text())),
        "{line}"
    );
}

/// A retired row is the same: nothing resumes, and the line says retired.
#[tokio::test]
async fn a_stored_session_whose_row_is_retired_is_not_resumed() {
    let fake = Fake::new();
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let db = Arc::new(Mutex::new(workspace_db(SESSION)));
    let records = records_on(Arc::clone(&db));
    let (sup, _, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&recorded_spec(&fake, KEY, SESSION))
        .await
        .unwrap();
    sup.shutdown().await;
    retire_worker(&db.lock().unwrap(), KEY, SESSION, T0 + 1.0, true).unwrap();

    let (next, next_logs, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    assert_eq!(next.load_stored().await.len(), 0);
    assert_eq!(argvs(&fake).len(), 1);
    let line = line_with(&next_logs, &format!("rpc: {SESSION} not resumed")).await;
    assert!(line.contains("sessions row is retired"), "{line}");
}

/// A start is refused before anything is recorded when the spec names a session with no live row: no child, no entry.
#[tokio::test]
async fn a_start_on_a_session_with_no_row_is_refused_and_records_nothing() {
    let fake = Fake::new();
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let db = Arc::new(Mutex::new(workspace_db(SESSION)));
    let records = records_on(Arc::clone(&db));
    let (sup, _, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    delete_row(&db, SESSION);
    let err = sup
        .start(&recorded_spec(&fake, KEY, SESSION))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Refused { .. }), "{err:?}");
    assert_eq!(
        err.message(),
        format!(
            "rpc {SESSION}: not started: its workspace has no sessions row for it (removed or renamed to another \
             session)"
        )
    );
    assert_eq!(argvs(&fake).len(), 0);
    assert!(
        sup.homes().await.unwrap().is_empty(),
        "no entry was written"
    );
    assert!(!store.exists(), "nothing was persisted");
    assert_eq!(
        no_record(&db.lock().unwrap(), KEY, SESSION).unwrap(),
        Some(NoRecord::Absent)
    );
}

/// A child already running when its row disappears is stopped by overlordd itself, one sweep later.
#[tokio::test]
async fn a_running_child_whose_row_disappears_is_stopped_by_the_sweep() {
    let fake = Fake::new();
    let clock = clock();
    let store = fake.root().join("session-host.json");
    let db = Arc::new(Mutex::new(workspace_db(SESSION)));
    let records = records_on(Arc::clone(&db));
    let (sup, logs, _) = supervisor(&fake, &clock, |o| {
        o.store = Some(store.clone());
        o.records = Some(Arc::clone(&records));
    });
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&recorded_spec(&fake, KEY, SESSION))
        .await
        .unwrap();
    assert!(sup.status(SESSION).await.unwrap().status.unwrap().running);

    // The first sweep is due at the tick after the load; the row goes while the child runs.
    delete_row(&db, SESSION);
    clock.advance(RECORD_SWEEP);
    sup.tick().await;
    let line = line_with(
        &logs,
        &format!("rpc: {SESSION} stopped: in workspace {KEY}, "),
    )
    .await;
    assert!(line.contains("has no sessions row for it"), "{line}");
    let running = || async {
        sup.status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    };
    for _ in 0..600 {
        if !running().await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!running().await, "the sweep never stopped it");
    // The stop dropped the entry: no tick restarts it.
    clock.advance(Duration::from_secs(60));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 1);
}

// ── spin-offs: ephemeral children ─────────────────────────────────────────────────────────────────────────────────

const SPINOFF: &str = "spinoff-a";

/// The spec of a spin-off of the fake's session: no restore, no env that names a session.
fn spinoff_spec(fake: &Fake) -> SpawnSpec {
    let mut spec = spec(fake);
    spec.session = SPINOFF.to_owned();
    spec.fork = Some(overlord_node_proto::session::Fork {
        source: fake.session_text(),
        session_dir: fake.root().join("fork").to_string_lossy().into_owned(),
    });
    spec
}

#[tokio::test]
async fn a_spinoff_is_never_written_to_the_store_and_never_loaded_from_it() {
    let fake = Fake::new();
    let store = fake.root().join("session-host.json");
    let (sup, logs, _) = supervisor(&fake, &clock(), |o| o.store = Some(store.clone()));
    sup.start(&spec(&fake)).await.unwrap();
    sup.start(&spinoff_spec(&fake)).await.unwrap();
    let stored = read_store(&store, &logs.log_fn());
    assert_eq!(
        stored.keys().map(String::as_str).collect::<Vec<_>>(),
        [SESSION]
    );

    let mut stale = entry(&fake, SPINOFF, "/w");
    stale.spec = spinoff_spec(&fake);
    write_store(&store, &BTreeMap::from([(SPINOFF.to_owned(), stale)])).unwrap();
    let (again, again_logs, _) = supervisor(&fake, &clock(), |o| o.store = Some(store.clone()));
    assert_eq!(again.load_stored().await, Vec::<String>::new());
    assert!(
        again_logs.has(&format!(
            "rpc: {SPINOFF} is not resumed: a spin-off lives for one overlordd run ({})",
            fake.session_text()
        )),
        "{:?}",
        again_logs.lines()
    );
    sup.shutdown().await;
}

#[tokio::test]
async fn a_spinoff_that_exits_is_dropped_never_restarted_and_its_tmpdir_goes() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.start(&spinoff_spec(&fake)).await.unwrap();
    let tmp = tmpdir_of(&fake, 0);
    assert!(tmp.is_dir());
    let pid = sup.foreground(SPINOFF).await.unwrap().unwrap().pid;
    fake.kill(pid, Signal::KILL);
    exits.next().await;
    assert!(
        logs.has(&format!(
            "rpc: {SPINOFF} spin-off exited SIGKILL: not restarted"
        )),
        "{:?}",
        logs.lines()
    );
    clock.advance(Duration::from_secs(600));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 1);
    assert_eq!(
        sup.status(SPINOFF).await.unwrap(),
        StatusReply {
            known: false,
            status: None
        }
    );
    assert!(!tmp.exists());
}

#[tokio::test]
async fn stopping_a_spinoff_removes_its_tmpdir_and_its_entry() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spinoff_spec(&fake)).await.unwrap();
    let tmp = tmpdir_of(&fake, 0);
    assert_eq!(sup.stop(SPINOFF).await.unwrap(), None);
    assert!(!tmp.exists());
    assert!(!sup.status(SPINOFF).await.unwrap().known);
}

#[tokio::test]
async fn a_spinoff_runs_as_a_documentalist_with_nothing_that_names_a_session_or_opens_the_api() {
    let fake = Fake::new()
        .with("OVERLORD_TOKEN", "t0ken")
        .with("OVERLORD_URL", "http://127.0.0.1:1")
        .with("OVERLORD_KEY", "/w")
        .with("OVERLORD_SESSION", "Main");
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let mut fork = spinoff_spec(&fake);
    fork.env = crate::spinoff::spinoff_env();
    sup.start(&fork).await.unwrap();
    let started = recorded(&fake)
        .into_iter()
        .find(|e| e["argv"].is_array())
        .unwrap();
    assert_eq!(started["overlordSession"], Value::Null);
    let env = &started["env"];
    for name in ["OVERLORD_TOKEN", "OVERLORD_URL", "OVERLORD_KEY"] {
        assert_eq!(env[name], Value::Null, "{name}");
    }
    assert_eq!(env["OVERLORD_PROFILE"], "documentalist");
    assert_eq!(env["OVERLORD_MAIN"], "0");
    sup.stop(SPINOFF).await.unwrap();
}
