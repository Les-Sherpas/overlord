//! An approved command's `sudo` asking for the password in the node's own dialog: a fake `sudo` behind the askpass
//! plays the user typing the password or cancelling the dialog. No osascript and no sudo run.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_core::exec::{Call, CallEnv, Exec, Ran};
use overlord_db::testdb;
use overlord_node_proto::{Body, ErrorCode, FrameId};
use serde_json::Value;

use super::super::{
    ASKPASS, Approvals, CANCELLED, CardState, Decision, NodeApprovals, PasswordPrompt,
    command_sha256, decide,
};
use super::{
    CWD, INSTALL, LAPTOP, LaptopProbe, Sent, ToCentral, approval, approved, approved_local,
    enrolled, keys, laptop, until,
};
use crate::node::link::Links;
use crate::node::session::{NodeSessions, NodeSessionsConfig};
use crate::node::uplink::{Uplink, UplinkConfig};
use crate::rpc::fake::{FakeHost, FakeRpc};

/// What the fake user types into the dialog: synthetic.
const PASSWORD: &str = "correct-horse-synthetic-7f3a";
const NODE_PATH: &str = "/opt/homebrew/bin:/usr/bin:/bin";

/// What the fake user does at the node's password dialog.
#[derive(Debug, Clone, Copy)]
enum AtTheDialog {
    Types,
    Cancels,
}

/// One run as the fake `sudo` saw it, while it ran.
#[derive(Debug, Clone)]
struct Seen {
    call: Call,
    askpass: PathBuf,
    askpass_script: String,
    askpass_mode: u32,
    dir_mode: u32,
    sudo_script: String,
    prompt: String,
    path: String,
}

/// A run's `sudo`, its askpass's dialog and the user at it: it reads the askpass the run's `SUDO_ASKPASS` names, and
/// the user types [`PASSWORD`] (which goes to `sudo` and nowhere else, so the command runs) or cancels the dialog (the
/// askpass leaves its mark; `sudo` fails).
#[derive(Debug)]
struct FakeSudo {
    user: AtTheDialog,
    seen: Mutex<Vec<Seen>>,
}

impl FakeSudo {
    fn new(user: AtTheDialog) -> FakeSudo {
        FakeSudo {
            user,
            seen: Mutex::new(Vec::new()),
        }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

impl Exec for FakeSudo {
    fn run(&self, call: &Call) -> Ran {
        let CallEnv::Add(env) = &call.env;
        let askpass = PathBuf::from(&env["SUDO_ASKPASS"]);
        let dir = askpass.parent().unwrap().to_owned();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        self.seen.lock().unwrap().push(Seen {
            call: call.clone(),
            askpass_script: std::fs::read_to_string(&askpass).unwrap(),
            askpass_mode: mode(&askpass),
            dir_mode: mode(&dir),
            sudo_script: std::fs::read_to_string(dir.join("sudo")).unwrap(),
            prompt: std::fs::read_to_string(dir.join("prompt")).unwrap(),
            path: env["PATH"].clone(),
            askpass,
        });
        match self.user {
            AtTheDialog::Types => Ran::ok("==> Installation successful!\n"),
            AtTheDialog::Cancels => {
                std::fs::write(dir.join(CANCELLED), b"").unwrap();
                Ran::code(1).with_err("sudo: a password is required\n")
            }
        }
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

struct Prompted {
    approvals: NodeApprovals,
    rpc: Arc<Mutex<FakeRpc>>,
    sent: Arc<Sent>,
    sudo: Arc<FakeSudo>,
    runs: tempfile::TempDir,
}

/// A node hosting session `S` in [`CWD`] whose runs ask for the password through its dialog, `user` at it.
fn prompted(user: AtTheDialog) -> Prompted {
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").cwd = Some(CWD.to_owned());
    let sent = Arc::new(Sent::default());
    let sudo = Arc::new(FakeSudo::new(user));
    let runs = tempfile::tempdir().unwrap();
    let approvals = NodeApprovals::new(
        Arc::new(FakeHost::of(Arc::clone(&rpc))),
        Arc::<Sent>::clone(&sent),
        Arc::<FakeSudo>::clone(&sudo),
        Arc::new(FakeClock::new(1_000.0)),
        Some(PasswordPrompt {
            runs_dir: runs.path().join("approval-runs"),
            path: NODE_PATH.to_owned(),
        }),
        approved(),
        &Env::empty(),
    );
    Prompted {
        approvals,
        rpc,
        sent,
        sudo,
        runs,
    }
}

impl Prompted {
    /// Session `S` asks for [`INSTALL`], the central approves it and sends its run as frame `c2`, and the node runs it.
    async fn approve_and_run(&self) -> String {
        let request = self
            .approvals
            .request("S", INSTALL, None, "Homebrew is not installed")
            .await
            .unwrap();
        self.approvals.approve(
            &FrameId("c1".to_owned()),
            &overlord_node_proto::ApproveBody {
                request: request.clone(),
                command_sha256: command_sha256(INSTALL),
            },
        );
        let run = self
            .approvals
            .take_run(&FrameId("c2".to_owned()), &request, INSTALL)
            .expect("the approved command is taken");
        self.approvals.execute(run).await;
        request
    }

    fn told(&self) -> Vec<String> {
        self.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter_map(|call| call.strip_prefix("prompt S ").map(str::to_owned))
            .collect()
    }

    /// The `error` frames the node sent: their code and the frame each names.
    fn errors(&self) -> Vec<(ErrorCode, String)> {
        self.sent
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Error(error) => Some((error.code, error.of.clone().unwrap().0)),
                _ => None,
            })
            .collect()
    }

    /// What is left under the runs' directory.
    fn left(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.runs.path().join("approval-runs"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }
}

#[tokio::test]
async fn a_sudo_asks_in_the_node_s_own_dialog_and_the_command_runs_once_the_user_types_the_password()
 {
    let node = prompted(AtTheDialog::Types);
    let request = node.approve_and_run().await;

    let seen = node.sudo.seen();
    assert_eq!(seen.len(), 1, "the approved command ran once");
    let run = &seen[0];
    assert_eq!(run.call.argv, ["/bin/sh", "-c", INSTALL]);
    assert_eq!(run.call.cwd.as_deref(), Some(Path::new(CWD)));
    assert_eq!(
        run.call.stdin, None,
        "the password never comes through stdin"
    );
    let dir = run.askpass.parent().unwrap();
    assert!(
        dir.starts_with(node.runs.path().join("approval-runs")),
        "{dir:?}"
    );
    assert_eq!(run.askpass, dir.join(ASKPASS));
    assert_eq!(
        run.dir_mode, 0o700,
        "the run's directory is the node user's alone"
    );
    assert_eq!(run.askpass_mode, 0o700);
    assert_eq!(
        run.path,
        format!("{}:{NODE_PATH}", dir.display()),
        "the run's own sudo comes first, then the node's PATH"
    );
    assert!(
        run.sudo_script.contains("exec /usr/bin/sudo -A \"$@\""),
        "{}",
        run.sudo_script
    );
    for word in ["/usr/bin/osascript", "with hidden answer", "-128"] {
        assert!(
            run.askpass_script.contains(word),
            "{word}: {}",
            run.askpass_script
        );
    }
    assert!(
        run.prompt.contains(INSTALL) && run.prompt.contains(&request),
        "the dialog names the approved command: {}",
        run.prompt
    );

    assert_eq!(node.errors(), Vec::new(), "nothing to refuse");
    let told = node.told();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].contains("exited 0") && !told[0].contains("cancelled"),
        "{told:?}"
    );
    assert_eq!(
        node.left(),
        Vec::<PathBuf>::new(),
        "the run's askpass is gone with it"
    );
    assert!(
        node.sent
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|body| !serde_json::to_string(body).unwrap().contains(PASSWORD))
            && told.iter().all(|t| !t.contains(PASSWORD)),
        "the password stays between the dialog and sudo"
    );
}

#[tokio::test]
async fn a_cancelled_prompt_is_answered_to_the_central_as_prompt_cancelled_and_told_to_the_session()
{
    let node = prompted(AtTheDialog::Cancels);
    let request = node.approve_and_run().await;

    assert_eq!(node.sudo.seen().len(), 1);
    assert_eq!(
        node.errors(),
        [(ErrorCode::PromptCancelled, "c2".to_owned())],
        "a typed answer naming the run's frame"
    );
    let told = node.told();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].contains(&request)
            && told[0].contains("cancelled its password prompt")
            && told[0].contains("exited 1"),
        "{told:?}"
    );
    assert_eq!(node.left(), Vec::<PathBuf>::new());
    assert!(
        node.approvals
            .take_run(&FrameId("c3".to_owned()), &request, INSTALL)
            .is_none(),
        "a cancelled run is not run again on the same approval"
    );
}

#[tokio::test]
async fn a_prompt_that_cannot_be_set_up_runs_nothing_and_answers_op_failed() {
    let node = prompted(AtTheDialog::Types);
    std::fs::write(
        node.runs.path().join("approval-runs"),
        b"a file, not a directory",
    )
    .unwrap();
    node.approve_and_run().await;

    assert_eq!(node.sudo.seen().len(), 0, "no run without its prompt");
    assert_eq!(node.errors(), [(ErrorCode::OpFailed, "c2".to_owned())]);
    let told = node.told();
    assert!(told[0].contains("did not run"), "{told:?}");
}

#[test]
fn prompt_cancelled_marks_only_the_approved_card_of_the_run_it_names() {
    let approvals = Approvals::default();
    for request in ["ap_1", "ap_2"] {
        approvals
            .requested(&laptop(), LAPTOP, approval(request, "S", INSTALL), 0.0)
            .unwrap();
    }
    approvals.sent(&laptop(), "ap_1", &FrameId("f1".to_owned()), true);
    approvals.sent(&laptop(), "ap_2", &FrameId("f2".to_owned()), true);
    assert!(approvals.advance(
        &laptop(),
        "ap_1",
        CardState::Pending,
        CardState::Approved,
        Some(1.0)
    ));
    approvals.cancelled(
        &overlord_node_proto::NodeId("nd_other".to_owned()),
        &FrameId("f1".to_owned()),
    );
    approvals.cancelled(&laptop(), &FrameId("f9".to_owned()));
    approvals.cancelled(&laptop(), &FrameId("f2".to_owned()));
    let state = |request| approvals.get(&laptop(), request).unwrap().state;
    assert_eq!(
        state("ap_1"),
        CardState::Approved,
        "another node, another frame: unchanged"
    );
    assert_eq!(
        state("ap_2"),
        CardState::Pending,
        "a card still waiting for the user is not cancelled"
    );
    approvals.cancelled(&laptop(), &FrameId("f1".to_owned()));
    assert_eq!(state("ap_1"), CardState::Cancelled);
}

#[tokio::test]
async fn a_cancelled_prompt_reaches_the_card_and_no_frame_carries_the_password() {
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
    let sudo = Arc::new(FakeSudo::new(AtTheDialog::Cancels));
    let runs = tempfile::tempdir().unwrap();
    let sessions = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::clone(&rpc))),
            home: runs.path().to_owned(),
            central: "https://central.test".to_owned(),
            uplink: Arc::new(uplink.sender()),
            clock: Arc::new(clock.clone()),
            exec: Arc::<FakeSudo>::clone(&sudo),
            snapshots: runs.path().join("snapshots"),
            sessions_root: runs.path().join("sessions"),
            prompt: Some(PasswordPrompt {
                runs_dir: runs.path().join("approval-runs"),
                path: NODE_PATH.to_owned(),
            }),
            local: approved_local(),
            vault: None,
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
    let request = sessions
        .approvals()
        .request("S", INSTALL, None, "Homebrew is not installed")
        .await
        .unwrap();
    until("the card", || links.approvals.get(&id, &request).is_some()).await;
    let approved = decide(
        &links,
        &id,
        &request,
        Decision::Approve {
            command_sha256: command_sha256(INSTALL),
        },
        1_001.0,
    )
    .await
    .unwrap();
    assert!(
        matches!(approved.state, CardState::Approved | CardState::Cancelled),
        "{approved:?}"
    );
    until("the cancelled prompt reached the card", || {
        links
            .approvals
            .get(&id, &request)
            .is_some_and(|card| card.state == CardState::Cancelled)
    })
    .await;
    assert_eq!(sudo.seen().len(), 1);

    let mut names = Vec::new();
    for text in crossed.lock().unwrap().iter() {
        assert!(!text.contains(PASSWORD), "{text}");
        keys(&serde_json::from_str::<Value>(text).unwrap(), &mut names);
    }
    assert!(
        crossed
            .lock()
            .unwrap()
            .iter()
            .any(|text| text.contains("prompt_cancelled")),
        "the cancel crossed the wire, typed"
    );
    let carriers: Vec<&String> = names
        .iter()
        .filter(|name| name.to_lowercase().contains("password"))
        .collect();
    assert_eq!(carriers, Vec::<&String>::new());
    serving.abort();
}
