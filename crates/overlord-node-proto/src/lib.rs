//! `overlord-node/1`: the frames a node and the central exchange over the node's uplink
//! (docs/design/distributed-overlord/README.md section 4), as types. Every frame is
//! `{ "v": 1, "id", "seq", "node", "t", "body" }`: [`Frame`] is the envelope, [`Body`] has one variant per `t`.
//!
//! The JSON Schemas in `contract/node/v1/` are generated from these types (`frame.schema.json`, one `<t>.schema.json`
//! per body); a test holds them to the committed copies, `just node-schemas` rewrites them, and
//! `scripts/gen-node-types.ts` turns `frame.schema.json` into `packages/api/src/node/frame.gen.ts`.
//!
//! [`decode`] is the only way a frame comes in: a major other than [`MAJOR`] is `version_unsupported`, a `t` this
//! major does not define is `unknown_type` (never ignored), a body that does not fit its type is `malformed`. Fields a
//! later minor adds are ignored when unknown. No field is free text a program reads: a `detail` or `why` is for a
//! person, and a session's own output travels as data inside `event`.

pub mod enroll;
pub mod host_exec;
pub mod replica;
pub mod session;
pub mod vault;

use std::borrow::Cow;
use std::fmt;
use std::fmt::Write as _;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use host_exec::{HostExecBody, HostExecResultBody};
use session::{
    Ask, AskReply, ImageContent, OwnerReviewReceipt, OwnerReviewRequest, SessionStatus, SpawnSpec,
    StreamingBehavior,
};
use vault::{GrantInfo, VaultBody, VaultResultBody, WindowInfo};

/// The protocol's major, the envelope's `v`. A breaking change is a new major and a new `contract/node/v<N>/`.
pub const MAJOR: u32 = 1;

/// A node, as the central's registry names it (minted at enrollment).
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct NodeId(pub String);

/// A frame's own id (a ULID): what an `ack` or an `error` names.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct FrameId(pub String);

/// A SHA-256 digest: 64 lowercase hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Sha256(String);

impl Sha256 {
    /// `hex` when it is 64 lowercase hexadecimal digits.
    pub fn parse(hex: &str) -> Result<Sha256, String> {
        let digits = hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if digits {
            Ok(Sha256(hex.to_owned()))
        } else {
            Err(format!(
                "{} is not a SHA-256 digest: 64 lowercase hexadecimal digits",
                Value::from(hex)
            ))
        }
    }

    /// The digest's 32 bytes, as their 64 lowercase hexadecimal digits.
    pub fn from_digest(digest: [u8; 32]) -> Sha256 {
        let mut out = String::with_capacity(64);
        for byte in digest {
            let _ = write!(out, "{byte:02x}");
        }
        Sha256(out)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Sha256 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Sha256::parse(&String::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl JsonSchema for Sha256 {
    fn schema_name() -> Cow<'static, str> {
        "Sha256".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A SHA-256 digest: 64 lowercase hexadecimal digits.",
            "type": "string",
            "pattern": "^[0-9a-f]{64}$"
        })
    }
}

/// One frame of `overlord-node/1`, either direction; `node` is the node it comes from or goes to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 frame")]
pub struct Frame {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub id: FrameId,
    /// The sender's frame counter: strictly increasing per node and direction, kept across reconnects, so a frame
    /// replayed from the outbox keeps its `seq` and the receiver drops one it already took.
    pub seq: u64,
    pub node: NodeId,
    #[serde(flatten)]
    pub body: Body,
}

impl Frame {
    /// A frame of this major.
    pub fn new(id: FrameId, seq: u64, node: NodeId, body: Body) -> Frame {
        Frame {
            v: MAJOR,
            id,
            seq,
            node,
            body,
        }
    }
}

/// What a frame says, by its `t`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "t", content = "body", rename_all = "snake_case")]
pub enum Body {
    /// Node to central, first on every connection.
    Hello(HelloBody),
    /// Node to central, every 15 s: the central never polls a node.
    Load(LoadBody),
    /// Central to node.
    Spawn(SpawnBody),
    /// Central to node.
    Send(SendBody),
    /// Central to node.
    Stop(StopBody),
    /// Central to node.
    Op(OpBody),
    /// Central to node: a node's session asks for a machine change through its overlord MCP tool, served by the
    /// central; the node makes it a request of its own and answers with its `approval`. Sent only to a node whose
    /// `hello` names `caps.ask_approval`.
    AskApproval(AskApprovalBody),
    /// Central to node: run one command on the node now, as the node daemon's user, and answer `exec_result`. Sent
    /// only to a node whose `hello` names `caps.exec`.
    Exec(ExecBody),
    /// Node to central: how an `exec` ended, by its `request`.
    ExecResult(ExecResultBody),
    /// Central to node: change the node's own `nodes.exec` ([`ExecMode`]) and answer `exec_mode_result`. The node
    /// applies a change that lets more run without asking only once its user approved it on the node itself. Sent
    /// only to a node whose `hello` names `caps.exec_mode`.
    ExecMode(ExecModeBody),
    /// Node to central: the node's `nodes.exec` after an `exec_mode`, by its `request`.
    ExecModeResult(ExecModeResultBody),
    /// Central to node: the central's release, which the node installs and restarts into. Sent only to a node whose
    /// `hello` names `caps.self_upgrade`.
    Upgrade(UpgradeBody),
    /// Central to node: a vault window's call (unlock, lock, find, read). Sent only to a vault node whose `load`
    /// advertises the provider's `vault:<provider>` capability and `vault-unlock`.
    Vault(VaultBody),
    /// Node to central: the answer to a `vault`, by its `request`, or a window opening or closing by itself.
    VaultResult(VaultResultBody),
    /// Central to node: one command on the vault node's Mac itself, or the close of its window ([`host_exec`]). Sent
    /// only to a vault node whose `load` advertises [`host_exec::CAPABILITY_HOST_EXEC`].
    HostExec(HostExecBody),
    /// Node to central: the answer to a `host_exec`, by its `request`.
    HostExecResult(HostExecResultBody),
    /// Node to central: a machine change waits for the user's answer.
    Approval(ApprovalBody),
    /// Central to node.
    Approve(ApproveBody),
    /// Central to node.
    Deny(DenyBody),
    /// Node to central.
    Event(EventBody),
    /// Node to central.
    Artifact(ArtifactBody),
    /// Node to central: a form a node's session raised, delivered as the central's own asks.
    Ask(Ask),
    /// Both directions: the central asks with `read`, the holder answers with `manifest`; `put` puts a session's
    /// transcript on a holder (docs/design/distributed-overlord README section 7, plan T9).
    Session(SessionBody),
    /// Central to node: send a session's session file from a byte on, and what it grows by after, as `event`s of kind
    /// `transcript`: the central's copy of it, which its panel reads. Sent only to a node whose `hello` names
    /// `caps.transcript_tail`.
    Tail(TailBody),
    /// Central to node: the sessions that run elsewhere, which the node joins its omp mesh as. Sent only to a node
    /// whose `hello` names `caps.mesh_bridge`.
    Peers(PeersBody),
    /// Both directions: a session's IRC message to a session on the other end's side. Sent only to a node whose
    /// `hello` names `caps.mesh_bridge`.
    Irc(IrcBody),
    /// Both directions: the receipt for an `irc`, by its `request`.
    IrcResult(IrcResultBody),
    /// Both directions: a centrally admitted owner review and its verified response.
    OwnerReview(OwnerReviewBody),
    /// Both directions.
    Ack(AckBody),
    /// Both directions.
    Error(ErrorBody),
}

/// [`FrameType`], its [`FrameType::ALL`], its `t` and its body's schema, from one list of `Variant => "t" (Body)`:
/// a frame type is named once, so none can be left out of `ALL` (and so out of the committed schemas and the fixture
/// test). The order is `FrameType`'s, which its JSON Schema keeps.
macro_rules! frame_types {
    ($($variant:ident => $tag:literal ($body:ty)),+ $(,)?) => {
        /// Every `t` of this major, the tag of [`Body`]'s variants.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum FrameType {
            $($variant,)+
        }

        impl FrameType {
            pub const ALL: [FrameType; [$($tag),+].len()] = [$(FrameType::$variant),+];

            /// Its `t`.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(FrameType::$variant => $tag,)+
                }
            }

            /// The JSON Schema of the body a frame of this `t` carries.
            fn body_schema(self) -> Schema {
                match self {
                    $(FrameType::$variant => schemars::schema_for!($body),)+
                }
            }
        }
    };
}

frame_types! {
    Hello => "hello" (HelloBody),
    Load => "load" (LoadBody),
    Spawn => "spawn" (SpawnBody),
    Send => "send" (SendBody),
    Stop => "stop" (StopBody),
    Op => "op" (OpBody),
    AskApproval => "ask_approval" (AskApprovalBody),
    Exec => "exec" (ExecBody),
    ExecResult => "exec_result" (ExecResultBody),
    ExecMode => "exec_mode" (ExecModeBody),
    ExecModeResult => "exec_mode_result" (ExecModeResultBody),
    Approval => "approval" (ApprovalBody),
    Approve => "approve" (ApproveBody),
    Deny => "deny" (DenyBody),
    Event => "event" (EventBody),
    Artifact => "artifact" (ArtifactBody),
    Ask => "ask" (Ask),
    Session => "session" (SessionBody),
    Tail => "tail" (TailBody),
    Upgrade => "upgrade" (UpgradeBody),
    Vault => "vault" (VaultBody),
    VaultResult => "vault_result" (VaultResultBody),
    HostExec => "host_exec" (HostExecBody),
    HostExecResult => "host_exec_result" (HostExecResultBody),
    Peers => "peers" (PeersBody),
    Irc => "irc" (IrcBody),
    IrcResult => "irc_result" (IrcResultBody),
    OwnerReview => "owner_review" (OwnerReviewBody),
    Ack => "ack" (AckBody),
    Error => "error" (ErrorBody),
}

impl Body {
    /// Its `t`.
    pub fn frame_type(&self) -> FrameType {
        match self {
            Body::Hello(_) => FrameType::Hello,
            Body::Load(_) => FrameType::Load,
            Body::Spawn(_) => FrameType::Spawn,
            Body::Send(_) => FrameType::Send,
            Body::Stop(_) => FrameType::Stop,
            Body::Op(_) => FrameType::Op,
            Body::AskApproval(_) => FrameType::AskApproval,
            Body::Exec(_) => FrameType::Exec,
            Body::ExecResult(_) => FrameType::ExecResult,
            Body::ExecMode(_) => FrameType::ExecMode,
            Body::ExecModeResult(_) => FrameType::ExecModeResult,
            Body::Approval(_) => FrameType::Approval,
            Body::Approve(_) => FrameType::Approve,
            Body::Deny(_) => FrameType::Deny,
            Body::Event(_) => FrameType::Event,
            Body::Artifact(_) => FrameType::Artifact,
            Body::Ask(_) => FrameType::Ask,
            Body::Session(_) => FrameType::Session,
            Body::Tail(_) => FrameType::Tail,
            Body::Upgrade(_) => FrameType::Upgrade,
            Body::Vault(_) => FrameType::Vault,
            Body::VaultResult(_) => FrameType::VaultResult,
            Body::HostExec(_) => FrameType::HostExec,
            Body::HostExecResult(_) => FrameType::HostExecResult,
            Body::Peers(_) => FrameType::Peers,
            Body::Irc(_) => FrameType::Irc,
            Body::IrcResult(_) => FrameType::IrcResult,
            Body::OwnerReview(_) => FrameType::OwnerReview,
            Body::Ack(_) => FrameType::Ack,
            Body::Error(_) => FrameType::Error,
        }
    }
}

/// `hello`: who the node is and what it can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelloBody {
    /// The majors the node speaks; the central refuses it with `version_unsupported` when it speaks none of them.
    pub majors: Vec<u32>,
    pub caps: NodeCaps,
    pub host: HostFacts,
    /// The Overlord release the node runs (`X.Y.Z`); absent from a node older than the self-upgrade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Feature levels of the node's overlordd.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCaps {
    /// The node feature's level: 1.
    pub nodes: u32,
    /// The session layer's level: 1 when the node binds `OVERLORD_URL` to the central's URL for each session it
    /// spawns (the central's `spawn` then carries the session's token: docs/design/distributed-overlord README §8);
    /// 0, or absent, from a node older than it, which the central sends no session.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub session_layer: u32,
    /// The approval asks' level: 1 when the node takes `ask_approval` frames (its sessions ask for a machine change
    /// through the central); 0, or absent, from a node older than it, which the central sends none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ask_approval: u32,
    /// The direct command level: 1 when the node takes `exec` frames (the central runs one command on it and reads
    /// back its exit code and output); 0, or absent, from a node older than it, which the central sends none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub exec: u32,
    /// The session move's level: 2 when the node takes the `session` frame, so a session's transcript may be read from
    /// and written to it (docs/design/distributed-overlord README section 7, plan T9); 0, or absent, from a node older
    /// than the frame, which would refuse it `malformed`, and no session is ever moved to or off it. Level 1 named no
    /// file in its `read`, so a central would ask a stopped session where its transcript is and the move would fail
    /// half way: a pair below 2 is refused before anything stops.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub session_move: u32,
    /// The transcript tail's level: 1 when the node takes `tail` frames and answers them with `transcript` events;
    /// 0, or absent, from a node older than it, which the central sends none and whose sessions it reads no
    /// transcript of.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub transcript_tail: u32,
    /// The self-upgrade's level: 1 when the node takes `upgrade` frames (it installs the central's release and
    /// restarts into it) and reports how that goes in its `load`'s `upgrade`; 0, or absent, from a node older than it,
    /// which the central sends none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub self_upgrade: u32,
    /// The mesh bridge's level: 1 when the node takes `peers`, `irc` and `irc_result` frames (its sessions and the
    /// central's message each other over omp's IRC, `agent://<pid>`, each host's overlordd joining its own omp mesh as
    /// the sessions that run elsewhere) and its `load` names its sessions on its mesh (`peers`); 0, or absent, from a
    /// node older than it, which the central sends none and whose sessions it reaches by no message.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mesh_bridge: u32,
    /// The exec mode's level: 1 when the node takes `exec_mode` frames and its `load` names its `exec_mode`; 0, or
    /// absent, from a node older than it, which the central sends none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub exec_mode: u32,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands a reference"
)]
fn is_zero(level: &u32) -> bool {
    *level == 0
}

/// The node's machine, as placement reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostFacts {
    /// Rust's `std::env::consts::OS`: `linux`.
    pub os: String,
    /// Rust's `std::env::consts::ARCH`: `aarch64`, `x86_64`.
    pub arch: String,
    pub cpus: u32,
    pub memory_total_bytes: u64,
    pub disk_free_bytes: u64,
    /// The tools found on the node (`brew`, `xcodebuild`): the capabilities placement matches a task's needs against.
    pub tools: Vec<String>,
}

/// `load`: the node's heartbeat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LoadBody {
    /// The sessions whose child runs now, by name.
    pub sessions: Vec<String>,
    /// The one-minute load average.
    pub load_average: f64,
    pub memory_free_bytes: u64,
    pub disk_free_bytes: u64,
    /// Spawns waiting to start.
    pub queue_len: u32,
    /// What the node can do beyond running sessions, as of its last probe: `vault:1password`, `vault:bitwarden`, and
    /// on a vault node `vault-unlock` and `authenticate:biometric` or `authenticate:ssh`.
    /// Absent from a node older than it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    /// Obsolete since the vault cutover: no node holds a grant any more, so this is always empty. Kept so that
    /// overlord-node/1 still accepts a `load` from a node that sends it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<GrantInfo>,
    /// The unlock windows open on the node (a vault node), no secret in them: a central that restarted learns them
    /// again here. Absent from a node older than windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<WindowInfo>,
    /// Where the node's move to the central's release stands; absent when none is under way and the last did not
    /// fail, and from a node older than the self-upgrade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<NodeUpgrade>,
    /// The sessions on the node's omp mesh, as they publish themselves there: the central joins its own mesh as each
    /// of them, so its sessions message them. Absent from a node older than the mesh bridge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<MeshPeer>,
    /// The node's own `nodes.exec` as it reads it now: `off` also when it cannot read it. Absent from a node older
    /// than the exec mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_mode: Option<ExecMode>,
}

/// A session on one host's omp mesh, as another host's overlordd publishes it on its own: the name it goes by (its
/// session's), where it runs and its state.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct MeshPeer {
    /// The session's name: the title its omp publishes, unique across every host.
    pub name: String,
    /// Its working directory on its own host.
    pub cwd: String,
    /// The state its omp publishes (`idle`, `running`, …), as omp spells it.
    pub status: String,
}

/// `peers`: every session the node's sessions may message that runs elsewhere (on the central or another node). The
/// node joins its omp mesh as each of them and leaves for one the list no longer names. Sent on each connection and
/// whenever the list changes, only to a node whose `hello` names `caps.mesh_bridge`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PeersBody {
    pub peers: Vec<MeshPeer>,
}

/// `irc`: one IRC message from a session to a session on another host, as omp's agent mesh carries it (`write
/// agent://<pid>`): the receiving host's overlordd delivers it on its own mesh from its peer named `from`, and answers
/// `irc_result` naming `request` with the mesh's receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IrcBody {
    /// The sender's id for this message, unique per message: the `irc_result` names it.
    pub request: String,
    /// The sending session's name.
    pub from: String,
    /// The sending agent within its session, as omp names it (`Main`, or a subagent's id).
    pub from_agent: String,
    /// The receiving session's name.
    pub to: String,
    /// The receiving agent within its session, as omp names it (`Main`, or a subagent's id).
    pub to_agent: String,
    pub body: String,
    /// omp's progress note (`agent://<id>?progress`): the receiver's per-peer budget does not count it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub progress: bool,
}

/// `irc_result`: the receiving mesh's receipt for an `irc`, by its `request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IrcResultBody {
    pub request: String,
    /// omp's receipt outcome: `injected`, `woken` or `revived` once the agent has the message; `failed` otherwise.
    pub outcome: String,
    /// Why it was not delivered, for the sender.
    pub error: Option<String>,
}

/// `upgrade`: the central's release, which the node must run. The central sends it after a `hello` whose `version`
/// differs, only to a node whose `hello` names `caps.self_upgrade`; older or newer, the node moves to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpgradeBody {
    /// `X.Y.Z`.
    pub version: String,
}

/// A node's move to the central's release, as its `load` reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeUpgrade {
    pub state: NodeUpgradeState,
    /// The release it moves to.
    pub version: String,
    /// Why it failed, for a person; absent while it goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// When this state began (epoch seconds): a new failure of the same release has a new `at`.
    pub at: f64,
}

/// Where a node's move to the central's release stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeUpgradeState {
    /// Downloading, checking and unpacking the release beside the running one: its sessions run on.
    Installing,
    /// Installed: waiting for its sessions' turns to end, then restarting into it.
    Restarting,
    /// The move failed: the node runs its own release still, and tries again on its next connection or on the
    /// central's next release.
    Failed,
}

/// `spawn`: start an omp session in one of the node's replicas. `spec` is the session host's own spec, unchanged:
/// its `restore` names the session file to reopen, none starts a new one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpawnBody {
    /// The replica, as a path relative to the node's home (`worktrees/<slug>`, `folders/<name>`).
    pub replica: String,
    /// The ticket that owns the session, by slug.
    pub ticket: Option<String>,
    pub spec: SpawnSpec,
}

/// `send`: something for a session's agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SendBody {
    pub session: String,
    pub message: SendMessage,
}

/// What `send` delivers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SendMessage {
    /// One of overlordd's notices: the node tells it on its local omp mesh as `overlord`, as the central does.
    Notice { text: String },
    /// A user's message; `behavior` queues it into a running turn.
    Prompt {
        text: String,
        #[serde(default)]
        behavior: Option<StreamingBehavior>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImageContent>,
    },
    /// The answer to form `request` that child `pid` raised.
    AskReply {
        pid: u32,
        request: String,
        reply: AskReply,
    },
    /// Abort the running turn.
    Abort,
}

/// `stop`: end a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StopBody {
    pub session: String,
    pub mode: StopMode,
    /// How long a `quiet` stop waits for the turn to end before it kills the child.
    pub deadline_secs: u32,
}

/// How `stop` ends a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopMode {
    /// Once the turn ended and no tool call runs; killed at the deadline.
    Quiet,
    /// Now.
    Kill,
}

/// `op`: a file or process operation on a replica the node holds the lease of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpBody {
    /// The replica, relative to the node's home.
    pub replica: String,
    /// The lease epoch the central holds for this node; a stale one is refused with `stale_epoch`.
    pub epoch: u64,
    pub op: Op,
}

/// What `op` does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Op {
    /// Snapshot the replica at its quiet point; the node answers with its [`replica::Manifest`] as an `artifact`.
    /// `generated` is the central's `nodes.replica.generated`: what of the replica stays behind.
    Snapshot {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        generated: Vec<replica::GeneratedEntry>,
    },
    /// Restore the replica from the artifact of digest `artifact`.
    Restore { artifact: Sha256 },
    /// `git fetch` these refs from the central's remote.
    Fetch { refs: Vec<String> },
    /// Run `command`, approved by the `approve` of `request`; the node runs it only when its SHA-256 is the approved
    /// one (`approval_mismatch` otherwise). The user denying or cancelling the node's confirm
    /// is answered with `prompt_cancelled`.
    Run { request: String, command: String },
}

/// `ask_approval`: what a node's session asked the central for, in its own words: the node checks the session is one
/// it hosts, mints the request and sends its `approval`; what it refuses, and later the user's answer and the run's
/// result, reach the session as notices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AskApprovalBody {
    pub session: String,
    /// The exact command line.
    pub command: String,
    /// The digest of the script the command fetches and runs, when it does.
    pub script_sha256: Option<Sha256>,
    /// Why, for the user.
    pub why: String,
}

/// The longest an `exec` may run, in seconds: the node stops it past its `timeout_s`, which is at most this.
pub const EXEC_TIMEOUT_MAX_S: u32 = 600;
/// An `exec`'s `timeout_s` when its caller names none.
pub const EXEC_TIMEOUT_DEFAULT_S: u32 = 60;
/// How much of each of an `exec`'s output streams the node keeps and sends back: the first this many bytes; the rest
/// is read and dropped, and the result says so.
pub const EXEC_OUTPUT_MAX_BYTES: usize = 256 * 1024;
/// The largest `stdin` an `exec` carries.
pub const EXEC_STDIN_MAX_BYTES: usize = 1024 * 1024;
/// The largest command an `exec` carries: its argv's bytes, together.
pub const EXEC_ARGV_MAX_BYTES: usize = 64 * 1024;

/// `exec`: one command the central runs on the node directly, with no session: the node daemon's user runs it, in
/// a process group of its own, with no terminal and no password prompt, and answers `exec_result` naming `request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecBody {
    /// The central's id for this run, unique per run: the `exec_result` names it.
    pub request: String,
    /// The program and its arguments, run as they are (no shell); a shell command travels as `["/bin/sh", "-c",
    /// <command>]`.
    #[schemars(length(min = 1))]
    pub argv: Vec<String>,
    /// An absolute directory on the node to run in; none: the node daemon's user's home.
    pub cwd: Option<String>,
    /// The node stops the command's process group past this many seconds.
    #[schemars(range(min = 1, max = EXEC_TIMEOUT_MAX_S))]
    pub timeout_s: u32,
    /// Text for the command's stdin; none: stdin is empty.
    pub stdin: Option<String>,
}

/// `exec_result`: how an `exec` ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecResultBody {
    /// The `exec`'s `request`.
    pub request: String,
    /// The command's exit code; none when it never started, or a signal ended it.
    pub exit_code: Option<i32>,
    /// The signal that ended it, when one did (the node's stop at its timeout among them).
    pub signal: Option<i32>,
    /// True when the node stopped it at its `timeout_s`.
    pub timed_out: bool,
    /// The first [`EXEC_OUTPUT_MAX_BYTES`] of its stdout, as lossy UTF-8.
    pub stdout: String,
    /// True when stdout had more than it carries.
    pub stdout_truncated: bool,
    /// The first [`EXEC_OUTPUT_MAX_BYTES`] of its stderr, as lossy UTF-8.
    pub stderr: String,
    pub stderr_truncated: bool,
    /// From its start to its end, in milliseconds.
    pub duration_ms: u64,
    /// Why the node did not run it, when it did not (a `cwd` that is no directory, a program not found, a node daemon
    /// running as root): for a person; `exit_code` and `signal` are then none.
    pub not_run: Option<String>,
}

/// What a node does with the central's commands, as its own `overlordd.json` sets it (`nodes.exec`): the node decides,
/// never the central. Ordered from the strictest: a change up this order lets more run without asking the node's user.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ExecMode {
    /// Every `exec` is refused, the read-only allowlist included.
    Off,
    /// The default: the read-only allowlist runs unattended; any other `exec`, and an approved machine change, runs
    /// only once the node's user approved it on the node.
    Approve,
    /// Every `exec`, and every machine change the user approved in the central's panel, runs with no confirm on the
    /// node.
    Unattended,
}

impl ExecMode {
    pub const ALL: [ExecMode; 3] = [ExecMode::Approve, ExecMode::Unattended, ExecMode::Off];

    /// Its value in `overlordd.json` and on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            ExecMode::Off => "off",
            ExecMode::Approve => "approve",
            ExecMode::Unattended => "unattended",
        }
    }

    /// The mode `text` names; none for any other text.
    pub fn parse(text: &str) -> Option<ExecMode> {
        ExecMode::ALL.into_iter().find(|mode| mode.as_str() == text)
    }
}

/// `exec_mode`: the central asks the node to set its own `nodes.exec` to `mode`, and the node answers
/// `exec_mode_result` naming `request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecModeBody {
    /// The central's id for this change, unique per change: the `exec_mode_result` names it.
    pub request: String,
    pub mode: ExecMode,
}

/// `exec_mode_result`: the node's `nodes.exec` once it handled an `exec_mode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecModeResultBody {
    /// The `exec_mode`'s `request`.
    pub request: String,
    /// The node's mode now: the one asked for once set, else the one it kept.
    pub mode: ExecMode,
    /// Why the node did not set the mode asked for (its user denied it on the node, it cannot ask them, its file cannot
    /// be written): for a person; none once set.
    pub not_set: Option<String>,
}

/// `approval`: a machine change a node's session wants to make, shown to the user before anything runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApprovalBody {
    /// The node's id for the request, named by `approve`, `deny` and `op` `run`.
    pub request: String,
    pub session: String,
    /// The exact command line.
    pub command: String,
    /// The digest of the script the command fetches and runs, when it does.
    pub script_sha256: Option<Sha256>,
    /// Why, for the user.
    pub why: String,
}

/// `approve`: the user approved the request, bound to the exact command's digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApproveBody {
    pub request: String,
    pub command_sha256: Sha256,
}

/// `deny`: the user refused the request; its command never runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DenyBody {
    pub request: String,
}

/// Sealed owner-review traffic with bounded reply admission and receipt ingestion.
pub const CAPABILITY_OWNER_REVIEW: &str = "owner-review:v3";

/// Internal owner review traffic, distinct from agent event streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OwnerReviewBody {
    Start {
        owner: String,
        run_id: String,
        request: OwnerReviewRequest,
        /// UTC epoch milliseconds: the node must not dispatch the native review at or after this time.
        expires_at_ms: u64,
    },
    Started {
        owner: String,
        run_id: String,
    },
    Refused {
        owner: String,
        run_id: String,
        detail: String,
    },
    Completed {
        owner: String,
        receipt: OwnerReviewReceipt,
    },
}

/// `event`: what happened in a session on the node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventBody {
    pub session: String,
    /// The session's event counter: in order, from 1; the central drops a `(node, session, seq)` it already took.
    pub seq: u64,
    pub event: SessionEvent,
}

/// What `event` reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionEvent {
    /// The session host's status of the session's child.
    Status { status: SessionStatus },
    /// One event of child `pid`'s agent (a message, a tool call, its progress), as the agent wrote it.
    Agent { pid: u32, event: Map<String, Value> },
    /// The agent withdrew form `request` of child `pid`.
    AskWithdrawn { pid: u32, request: String },
    /// Bytes of the session file `file` (the path the node's `tail` named) from byte `offset`, base64 in `data`: sent
    /// only after a `tail` of it, at most one [`TAIL_PIECE_BYTES`] each.
    Transcript {
        file: String,
        offset: u64,
        data: String,
    },
}

/// The most one `transcript` event carries, before base64: under the central's message cap with room to spare.
pub const TAIL_PIECE_BYTES: usize = 1024 * 1024;

/// `tail`: send the session file `file` of `session` from byte `from` on, then what it grows by. `file` is the path the
/// node's own `status` named, which the node refuses outside its sessions root; `from` is the length of the central's
/// copy. A later `tail` of the session replaces the earlier one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TailBody {
    pub session: String,
    pub file: String,
    pub from: u64,
}

/// `artifact`: a piece of a bundle or file the central asked for; `sha256` is the digest of the whole artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArtifactBody {
    pub sha256: Sha256,
    pub total_bytes: u64,
    /// Where this piece starts in the artifact.
    pub offset: u64,
    /// The piece, base64.
    pub data: String,
}

/// `session`: one session's transcript — the session file omp writes and the directory beside it, where its subagent
/// and advisor transcripts live — moved between holders (docs/design/distributed-overlord README section 7, decision
/// D8, plan T9). Both directions, and chunked: a transcript runs to tens of megabytes, past the uplink's message cap,
/// so no frame carries a whole one. A read is `read`, then the holder's `manifest`, a `piece` per chunk, then `done`;
/// a write is `put`, then the caller's pieces, then `done`. Only a holder whose `hello` says
/// [`NodeCaps::session_move`] is sent one: an older one would refuse it `malformed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionBody {
    /// The session whose transcript this is, as both sides name it; one transfer per session at a time.
    pub session: String,
    pub op: SessionOp,
}

/// One step of a transcript transfer. Each file travels as the manifest that names its digest and size, then one
/// [`SessionOp::Piece`] per chunk, so no message ever carries a whole transcript. `dir` is the bucket omp keeps a
/// session in (`-srv-app-a1b2c3`, one path component), so the transcript lands in the destination's own sessions root
/// under the same name and neither side ever names a path on the other machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionOp {
    /// Caller to holder: send me your copy of this session's transcript. `file` is the session file as the holder's
    /// own status reported it, before the caller stopped the session: by the time this frame arrives the holder's
    /// child is gone, so the frame carries the path rather than the holder asking a stopped session for one.
    Read { file: String },
    /// Holder to caller: what my copy holds, its pieces following.
    Manifest {
        dir: String,
        files: Vec<SessionFile>,
    },
    /// Caller to holder: take this transcript, its pieces following. `dir` is the bucket it goes in, one path
    /// component under the holder's own sessions root.
    Put {
        dir: String,
        files: Vec<SessionFile>,
    },
    /// One chunk of the file at `path`, base64, starting at `offset`. `sha256` and `total_bytes` are of the whole
    /// file and repeat on every chunk, so a receiver writes a chunk whose first it never saw.
    Piece {
        path: String,
        sha256: Sha256,
        total_bytes: u64,
        offset: u64,
        data: String,
    },
    /// Holder to caller: the transfer is over. `have` says every byte landed and every digest matched; `file` is the
    /// session file's path on this holder — what the caller resumes the session on — and `digest` the digest of the
    /// holder's own tree once written, which is what a move compares with the tree it sent (the two are equal exactly
    /// when the transcript is the same, byte for byte, at both ends). `detail` says why not when `have` is false.
    Done {
        have: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        digest: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// Either way: stop the transfer — a digest that did not match, a refusal, or a caller that gave up.
    Abort { why: String },
}

/// One file of a session's transcript, as a manifest names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionFile {
    /// Its path, relative to the transfer's `dir` — the session file's own name
    /// (`2026-12-13T06-15-12-238Z_01a26e0a-826e-734d-8f26-a73c6e524f5a.jsonl`) and, under it, the directory omp
    /// keeps beside it (`2026-12-13T06-15-12-238Z_01a26e0a-826e-734d-8f26-a73c6e524f5a/local/2.log`), which holds
    /// its subagent transcripts. Relative, so the same transcript lands under the destination's own sessions root:
    /// the caller never names a path on a machine that is not its own.
    pub path: String,
    pub size: u64,
    pub sha256: Sha256,
}

/// `ack`: every frame of the peer up to `through` (its `seq`) is taken; the sender may drop them from its outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AckBody {
    pub through: u64,
}

/// `error`: a frame was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorBody {
    pub code: ErrorCode,
    /// The refused frame, when its id could be read.
    pub of: Option<FrameId>,
    /// The majors the refusing side speaks, with `version_unsupported`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub majors: Vec<u32>,
    /// For a person; no program reads it.
    pub detail: String,
}

/// Why a frame was refused. Closed: a receiver refuses a code it does not know. A code is added only where its
/// receiver is sure to know it (decision D18): `op_failed` answers an `op`, which only a central that knows it sends;
/// `prompt_cancelled` answers an `op` `run`, which no released central sends without knowing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The frame's `v`, or every major of a `hello`, is one this side does not speak.
    VersionUnsupported,
    /// The target node is offline or unknown; a spawn on it is refused, never moved.
    NodeUnavailable,
    /// A command to run is not the one approved.
    ApprovalMismatch,
    /// The replica's lease epoch is not the current one.
    StaleEpoch,
    /// The frame's `t` is not one of this major.
    UnknownType,
    /// The node is not enrolled, or its key was revoked.
    Unauthenticated,
    /// The frame's `id` was already taken with another `seq`.
    Replay,
    /// The frame is not JSON, or its envelope or body does not fit its type.
    Malformed,
    /// An `op` the node took could not be carried out (its replica is not on the node, git failed, the node's
    /// outbox filled partway through its artifact); `detail` says which. Nothing of it is to be used.
    OpFailed,
    /// The user denied or cancelled a prompt on the node itself during an approved `run`, or left it unanswered: the
    /// node's own confirm of the command (then nothing ran), or the password prompt of a `sudo` in it (`sudo`'s askpass:
    /// what needed the password did not run). `detail` says which. The password, typed or not, never leaves the node.
    PromptCancelled,
}

impl ErrorCode {
    /// Its wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::VersionUnsupported => "version_unsupported",
            ErrorCode::NodeUnavailable => "node_unavailable",
            ErrorCode::ApprovalMismatch => "approval_mismatch",
            ErrorCode::StaleEpoch => "stale_epoch",
            ErrorCode::UnknownType => "unknown_type",
            ErrorCode::Unauthenticated => "unauthenticated",
            ErrorCode::Replay => "replay",
            ErrorCode::Malformed => "malformed",
            ErrorCode::OpFailed => "op_failed",
            ErrorCode::PromptCancelled => "prompt_cancelled",
        }
    }
}

/// Why [`decode`] refused a frame: what the receiver answers as an `error` frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: ErrorCode,
    pub of: Option<FrameId>,
    pub detail: String,
}

impl Refusal {
    fn new(code: ErrorCode, of: Option<FrameId>, detail: String) -> Refusal {
        Refusal { code, of, detail }
    }

    /// The `error` body that answers the refused frame.
    pub fn to_body(&self) -> ErrorBody {
        let majors = if self.code == ErrorCode::VersionUnsupported {
            vec![MAJOR]
        } else {
            Vec::new()
        };
        ErrorBody {
            code: self.code,
            of: self.of.clone(),
            majors,
            detail: self.detail.clone(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for Refusal {}

/// One frame from its JSON text.
pub fn decode(text: &str) -> Result<Frame, Refusal> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| Refusal::new(ErrorCode::Malformed, None, format!("not JSON: {e}")))?;
    decode_value(value)
}

/// One frame from its JSON value: the major first, then the `t`, then the whole frame.
pub fn decode_value(value: Value) -> Result<Frame, Refusal> {
    let Value::Object(fields) = &value else {
        return Err(Refusal::new(
            ErrorCode::Malformed,
            None,
            "a frame is not a JSON object".to_owned(),
        ));
    };
    let of = fields
        .get("id")
        .and_then(Value::as_str)
        .map(|id| FrameId(id.to_owned()));
    match fields.get("v").and_then(Value::as_u64) {
        Some(v) if v == u64::from(MAJOR) => {}
        Some(v) => {
            return Err(Refusal::new(
                ErrorCode::VersionUnsupported,
                of,
                format!("major {v}; this side speaks {MAJOR}"),
            ));
        }
        None => {
            return Err(Refusal::new(
                ErrorCode::Malformed,
                of,
                "the frame's v is not a non-negative integer".to_owned(),
            ));
        }
    }
    let Some(t) = fields.get("t") else {
        return Err(Refusal::new(
            ErrorCode::Malformed,
            of,
            "the frame has no t".to_owned(),
        ));
    };
    if FrameType::deserialize(t).is_err() {
        return Err(Refusal::new(
            ErrorCode::UnknownType,
            of,
            format!("t {t} is not a frame type of major {MAJOR}"),
        ));
    }
    serde_json::from_value(value).map_err(|e| Refusal::new(ErrorCode::Malformed, of, e.to_string()))
}

/// The JSON Schemas `contract/node/v1/` commits, by file name: the envelope, one per body, then enrollment's request
/// and reply, then the uplink's challenge offer and answer: these travel before any frame.
pub fn schemas() -> Vec<(String, Value)> {
    let to_value = |schema: Schema| serde_json::to_value(schema).unwrap_or(Value::Null);
    let mut files = vec![(
        "frame.schema.json".to_owned(),
        to_value(schemars::schema_for!(Frame)),
    )];
    for t in FrameType::ALL {
        files.push((
            format!("{}.schema.json", t.as_str()),
            to_value(t.body_schema()),
        ));
    }
    files.push((
        "enroll-request.schema.json".to_owned(),
        to_value(schemars::schema_for!(enroll::EnrollRequest)),
    ));
    files.push((
        "enroll-reply.schema.json".to_owned(),
        to_value(schemars::schema_for!(enroll::EnrollReply)),
    ));
    files.push((
        "challenge-offer.schema.json".to_owned(),
        to_value(schemars::schema_for!(enroll::ChallengeOffer)),
    ));
    files.push((
        "challenge-answer.schema.json".to_owned(),
        to_value(schemars::schema_for!(enroll::ChallengeAnswer)),
    ));
    files.push((
        "challenge-accept.schema.json".to_owned(),
        to_value(schemars::schema_for!(enroll::ChallengeAccept)),
    ));
    files.push((
        "manifest.schema.json".to_owned(),
        to_value(schemars::schema_for!(replica::Manifest)),
    ));
    files
}

#[cfg(test)]
mod tests;
