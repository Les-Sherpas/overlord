#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! An in-process fake node for tests: a real [`Uplink`] linked to the central's [`Links`] over an in-process wire,
//! whose frames a [`FakeHost`] plays as the node's session host would, reporting each session's status in `event`
//! frames. No socket, no process.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_db::Db;
use overlord_node_proto::host_exec::{HostExecAnswer, HostExecRefusal, HostExecResultBody};
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::vault::{Authenticate, VaultAnswer, VaultRefusal, VaultResultBody};
use overlord_node_proto::{
    AskApprovalBody, Body, EventBody, ExecBody, ExecMode, ExecModeResultBody, HelloBody, HostFacts,
    LoadBody, MAJOR, NodeCaps, SendMessage, SessionEvent,
};

use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::Links;
use crate::node::node_exec;
use crate::node::node_vault::NodeVault;
use crate::node::node_vault::fake::FakeVaultWorld;
use crate::node::session::Outgoing;
use crate::node::tail::NodeTails;
use crate::node::transfer::{Sends, Transfers};
use crate::node::uplink::{Dial, OutboxFull, Probe, Uplink, UplinkConfig, UplinkSender};
use crate::node::wire::Wire;
use crate::rpc::backend::{Backend, BoxFuture};
use crate::rpc::fake::{FakeHost, FakeRpc};

/// The free disk and memory every fake node reports, in bytes: over any default placement floor.
pub const FAKE_NODE_FREE_BYTES: u64 = 64 << 30;

#[derive(Debug)]
struct ToCentral {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
}

impl Dial for ToCentral {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        Box::pin(async move { Ok::<_, Error>(node) })
    }
}

/// What a fake node says of itself in its `hello`: the levels the central reads before it sends it a session, an
/// approval ask, or a transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeCaps {
    pub session_layer: u32,
    pub ask_approval: u32,
    pub session_move: u32,
    pub exec: u32,
    pub transcript_tail: u32,
}

impl FakeCaps {
    /// A node of this release: it takes a session's layer, a session's approval ask, a transcript, a direct command
    /// and a transcript tail.
    pub const FULL: FakeCaps = FakeCaps {
        session_layer: 1,
        ask_approval: 1,
        session_move: 2,
        exec: 1,
        transcript_tail: 1,
    };
}

/// The fake node's `hello` and `load`: the tools and the levels its `hello` says, and its vault's capabilities and
/// windows when it holds one.
#[derive(Debug)]
struct NodeProbe {
    tools: Vec<String>,
    caps: FakeCaps,
    vault: Option<Arc<NodeVault>>,
    exec_mode: Arc<Mutex<ExecMode>>,
}

/// The fake node's uplink as its vault sends on it: the vault is built and probed before the uplink connects, so the
/// first `load` carries its capabilities.
#[derive(Debug, Default)]
struct LateUplink(OnceLock<UplinkSender>);

impl Outgoing for LateUplink {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        match self.0.get() {
            Some(sender) => sender.send(body),
            None => Err(OutboxFull {
                bytes: 0,
                frame_bytes: 0,
                max_bytes: 0,
            }),
        }
    }
}

impl Probe for NodeProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            version: None,
            majors: vec![MAJOR],
            caps: NodeCaps {
                self_upgrade: 0,
                nodes: 1,
                session_layer: self.caps.session_layer,
                ask_approval: self.caps.ask_approval,
                session_move: self.caps.session_move,
                exec: self.caps.exec,
                transcript_tail: self.caps.transcript_tail,
                mesh_bridge: 0,
                exec_mode: self.caps.exec,
            },
            host: HostFacts {
                os: "linux".to_owned(),
                arch: "aarch64".to_owned(),
                cpus: 8,
                memory_total_bytes: FAKE_NODE_FREE_BYTES,
                disk_free_bytes: FAKE_NODE_FREE_BYTES,
                tools: self.tools.clone(),
            },
        }
    }

    fn load(&self) -> LoadBody {
        let crate::node::node_vault::NodeVaultFacts {
            capabilities,
            windows,
        } = self
            .vault
            .as_ref()
            .map_or_else(Default::default, |v| v.facts());
        LoadBody {
            upgrade: None,
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: FAKE_NODE_FREE_BYTES,
            disk_free_bytes: FAKE_NODE_FREE_BYTES,
            queue_len: 0,
            capabilities,
            grants: Vec::new(),
            windows,
            peers: Vec::new(),
            exec_mode: Some(*self.exec_mode.lock().unwrap()),
        }
    }
}

/// Report `session`'s status as the node's next event of it.
async fn report(
    sender: &UplinkSender,
    host: &FakeHost,
    seqs: &mut BTreeMap<String, u64>,
    session: &str,
) {
    let Some(status) = host.status(session).await.unwrap().status else {
        return;
    };
    let seq = seqs.entry(session.to_owned()).or_default();
    *seq += 1;
    sender
        .send(Body::Event(EventBody {
            session: session.to_owned(),
            seq: *seq,
            event: SessionEvent::Status { status },
        }))
        .unwrap();
}

/// The fake node's transfer answers, sent up its uplink.
#[derive(Debug)]
struct UplinkSends(UplinkSender);

impl Sends for UplinkSends {
    fn send(&self, body: Body) -> Result<(), Error> {
        self.0
            .send(body)
            .map(|_| ())
            .map_err(|full| Error::internal(full.to_string()))
    }
}

/// Send what the tailed session files grew by, each piece the session's next event.
fn push_tails(tails: &NodeTails, sender: &UplinkSender, seqs: &mut BTreeMap<String, u64>) {
    tails.push(None, &|| sender.backlog_bytes(), &mut |session, event| {
        let seq = seqs.entry(session.to_owned()).or_default();
        *seq += 1;
        sender
            .send(Body::Event(EventBody {
                session: session.to_owned(),
                seq: *seq,
                event,
            }))
            .is_ok()
    });
}

/// The fake node: each frame of the central's played on `host`, the node's home `/node/home`, its sessions root
/// `sessions`. An `ask_approval` is recorded in `asks` and answers nothing: a real node mints a request and sends its
/// own `approval` frame, which is `node::approval`'s own business. An `exec` runs on this machine as a node's does
/// ([`node_exec::run`], with this process's `PATH`, in `sessions` when it names no directory), recorded in `execs`. A
/// `tail` is run as a node's ([`NodeTails`]), what the files grew by sent after each frame and every 5 ms, as a node's
/// poll does. A `vault` goes to the node's vault when it holds one ([`link_fake_vault_node`]), else it is refused
/// `unavailable` as a node with no vault refuses it; a `host_exec` likewise, as a vault node's or as a node with no Mac
/// helper refuses it. An `exec_mode` sets `exec_mode` as a node whose user approves it
/// does (the node's own decision is [`node_exec::NodeExecs::set_mode`]'s business).
async fn play(
    mut uplink: Uplink,
    host: FakeHost,
    asks: Arc<Mutex<Vec<AskApprovalBody>>>,
    execs: Arc<Mutex<Vec<ExecBody>>>,
    exec_mode: Arc<Mutex<ExecMode>>,
    sessions: PathBuf,
    vault: Option<Arc<NodeVault>>,
) {
    let sends = UplinkSends(uplink.sender());
    let transfers = Transfers::new();
    let tails = NodeTails::new();
    let sender = uplink.sender();
    let mut seqs = BTreeMap::new();
    loop {
        let frame = tokio::select! {
            frame = uplink.recv() => match frame {
                Some(frame) => frame,
                None => return,
            },
            () = tokio::time::sleep(std::time::Duration::from_millis(5)) => {
                push_tails(&tails, &sender, &mut seqs);
                continue;
            }
        };
        match frame.body {
            Body::Tail(tail) => {
                let _ = tails.ask(&sessions, tail);
            }
            Body::AskApproval(ask) => {
                asks.lock().unwrap().push(ask);
            }
            Body::Exec(exec) => {
                execs.lock().unwrap().push(exec.clone());
                let (sender, home) = (uplink.sender(), sessions.clone());
                tokio::spawn(async move {
                    let path = std::env::var("PATH").unwrap_or_default();
                    let env = Env::empty().with("PATH", path);
                    let result = node_exec::run(&exec, &env, &home).await;
                    sender.send(Body::ExecResult(result)).unwrap();
                });
            }
            Body::ExecMode(change) => {
                *exec_mode.lock().unwrap() = change.mode;
                sender
                    .send(Body::ExecModeResult(ExecModeResultBody {
                        request: change.request,
                        mode: change.mode,
                        not_set: None,
                    }))
                    .unwrap();
            }
            Body::Session(body) => {
                transfers.handle_frame(&sessions, &sends, body);
            }
            Body::Vault(body) => match &vault {
                Some(vault) => vault.handle(body),
                None => {
                    sender
                        .send(Body::VaultResult(VaultResultBody {
                            request: Some(body.request),
                            answer: VaultAnswer::Refused {
                                code: VaultRefusal::Unavailable,
                                detail: "this node holds no vault".to_owned(),
                            },
                        }))
                        .unwrap();
                }
            },
            Body::HostExec(body) => match &vault {
                Some(vault) => vault.handle_host_exec(body),
                None => {
                    sender
                        .send(Body::HostExecResult(HostExecResultBody {
                            request: body.request,
                            answer: HostExecAnswer::Refused {
                                code: HostExecRefusal::Unavailable,
                                mode: None,
                                detail: "this node holds no Mac helper".to_owned(),
                            },
                        }))
                        .unwrap();
                }
            },
            Body::Spawn(spawn) => {
                let session = spawn.spec.session.clone();
                let cwd = format!("/node/home/{}", spawn.replica);
                let label = spawn.spec.label.clone().unwrap_or_default();
                host.home(&session, &cwd, &label).await.unwrap();
                let spec = SpawnSpec {
                    cwd: Some(cwd),
                    ..spawn.spec
                };
                let _ = host.start(&spec).await;
                report(&sender, &host, &mut seqs, &session).await;
            }
            Body::Send(send) => {
                let session = send.session;
                let _ = match send.message {
                    SendMessage::Prompt {
                        text,
                        behavior,
                        images,
                    } => host.prompt(&session, &text, behavior, &images).await,
                    SendMessage::Notice { text } => host.notify(&session, &text).await,
                    SendMessage::Abort => host.abort(&session).await,
                    SendMessage::AskReply {
                        pid,
                        request,
                        reply,
                    } => host.answer(&session, pid, &request, &reply).await,
                };
            }
            Body::Stop(stop) => {
                host.stop(&stop.session).await.unwrap();
                // As the node does once no child runs: the placement waits on it.
                let seq = seqs.entry(stop.session.clone()).or_default();
                *seq += 1;
                sender
                    .send(Body::Event(EventBody {
                        session: stop.session,
                        seq: *seq,
                        event: SessionEvent::Status {
                            status: SessionStatus::not_running(None),
                        },
                    }))
                    .unwrap();
            }
            _ => {}
        }
        push_tails(&tails, &sender, &mut seqs);
    }
}

/// A fake node linked to the central.
pub struct FakeNode {
    /// The central's uplinks, the fake node's among them.
    pub links: Arc<Links>,
    /// The node's own session host: what reached the node.
    pub rpc: Arc<Mutex<FakeRpc>>,
    /// What the node sends the central, beside what it plays.
    pub sender: UplinkSender,
    /// Every approval ask the central sent it, in order.
    pub asks: Arc<Mutex<Vec<AskApprovalBody>>>,
    /// Every `exec` the central sent it, in order.
    pub execs: Arc<Mutex<Vec<ExecBody>>>,
    /// Its `nodes.exec`, as its `load` reports it and an `exec_mode` sets it.
    pub exec_mode: Arc<Mutex<ExecMode>>,
    /// The node's omp sessions root, where a transcript moved to it lands.
    pub sessions: tempfile::TempDir,
    /// The vault it holds ([`link_fake_vault_node`]): a real [`NodeVault`] on a fake platform and fake CLIs.
    pub vault: Option<Arc<NodeVault>>,
    pub task: tokio::task::JoinHandle<()>,
}

/// Until `ready` holds, letting the node and the central run; a yielded task is not a task the runtime must run, so the
/// wait is on the timer (1 ms, at most 2 s) rather than on `yield_now`.
pub async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if ready() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    panic!("never ready");
}

/// Enroll `name` in the central's registry `db` and link it to a [`Links`] of its own, reporting `tools` and
/// [`FakeCaps::FULL`]; returns once it is online.
pub async fn link_fake_node(db: Arc<Mutex<Db>>, name: &str, tools: &[&str]) -> FakeNode {
    link_fake_node_with(db, name, tools, 1, 2).await
}

/// [`link_fake_node`] for a node whose `hello` says `session_layer` and takes an approval ask.
pub async fn link_fake_node_with(
    db: Arc<Mutex<Db>>,
    name: &str,
    tools: &[&str],
    session_layer: u32,
    session_move: u32,
) -> FakeNode {
    link_fake_node_to(
        Links::on_testdb(Arc::new(FakeClock::new(1_000.0))),
        db,
        name,
        tools,
        FakeCaps {
            session_layer,
            ask_approval: 1,
            session_move,
            exec: 1,
            transcript_tail: 1,
        },
    )
    .await
}

/// [`link_fake_node`] into `links`, the central's own (the one its API and its session host share), which another
/// fake node may share; its `hello` says `caps`. Returns once it is online.
pub async fn link_fake_node_to(
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    name: &str,
    tools: &[&str],
    caps: FakeCaps,
) -> FakeNode {
    link_fake_node_on(links, db, name, tools, caps).await
}

/// [`link_fake_node`] into `links`, the central's own (the one its API and its session host share), with the levels
/// `caps` its `hello` reports.
pub async fn link_fake_node_on(
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    name: &str,
    tools: &[&str],
    caps: FakeCaps,
) -> FakeNode {
    link(links, db, name, tools, caps, None).await
}

/// [`link_fake_node_on`] for a vault node: a real [`NodeVault`] opening windows with Touch ID on `world`'s
/// [`FakePlatform`] and its fake `op` and `bw` (whose log `world.log()` reads), probed before the node connects, so its
/// first `load` advertises what it can open. Its windows' timers run on `world.clock`.
///
/// [`FakePlatform`]: crate::node::node_vault::fake::FakePlatform
pub async fn link_fake_vault_node(
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    name: &str,
    caps: FakeCaps,
    world: &FakeVaultWorld,
) -> FakeNode {
    link(links, db, name, &[], caps, Some(world)).await
}

async fn link(
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    name: &str,
    tools: &[&str],
    caps: FakeCaps,
    world: Option<&FakeVaultWorld>,
) -> FakeNode {
    let late = Arc::new(LateUplink::default());
    let vault = match world {
        Some(world) => {
            let uplink: Arc<dyn Outgoing> = late.clone();
            let vault = world.vault_node(Authenticate::Biometric, uplink);
            vault.probe().await;
            Some(vault)
        }
        None => None,
    };
    let pkcs8 = generate_key().unwrap();
    let node = {
        let db = db.lock().unwrap();
        let code = issue(&db, name, 100.0).unwrap();
        redeem(
            &db,
            &code.code,
            &public_key(&pkcs8).unwrap(),
            "hub-instance",
            101.0,
        )
        .unwrap()
    };
    let identity = NodeIdentity::new("http://central.test", node, &pkcs8).unwrap();
    let clock = FakeClock::new(1_000.0);
    let exec_mode = Arc::new(Mutex::new(ExecMode::Approve));
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&links),
            db,
        }),
        Arc::new(NodeProbe {
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
            caps,
            vault: vault.clone(),
            exec_mode: Arc::clone(&exec_mode),
        }),
        Arc::new(clock),
    );
    let _ = late.0.set(uplink.sender());
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let sender = uplink.sender();
    let asks = Arc::new(Mutex::new(Vec::new()));
    let execs = Arc::new(Mutex::new(Vec::new()));
    let sessions = tempfile::tempdir().unwrap();
    let task = tokio::spawn(play(
        uplink,
        FakeHost::of(Arc::clone(&rpc)),
        Arc::clone(&asks),
        Arc::clone(&execs),
        Arc::clone(&exec_mode),
        sessions.path().to_owned(),
        vault.clone(),
    ));
    let online = Arc::clone(&links);
    until(|| online.node_named(name).is_some_and(|n| n.online)).await;
    FakeNode {
        links,
        rpc,
        sender,
        asks,
        execs,
        exec_mode,
        sessions,
        vault,
        task,
    }
}
