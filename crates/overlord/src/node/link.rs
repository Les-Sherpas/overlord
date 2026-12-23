//! The central's end of the nodes' uplinks (docs/design/distributed-overlord/README.md sections 3 and 4): [`Links`]
//! holds each enrolled node's connection while it is up, what its last `hello` and `load` said, and where its frames
//! stand; [`Links::serve`] runs one connection.
//!
//! A connection: the sealed handshake ([`super::channel`]). The central offers a fresh challenge with a fresh
//! ephemeral X25519 key and its long-term key; the node answers with its own ephemeral key, signed over the handshake's
//! transcript, and the registry checks the signature against the node's enrolled keys ([`registry::verify_signed`]); a
//! refusal is an `unauthenticated` `error` frame and the end. An accepted node gets the central's `ChallengeAccept`,
//! signed over the same transcript with the central's key, and from then on every message both ways is sealed: an
//! `ack` naming the last of its frames the central took, then its `hello`, what its outbox still held, and live frames.
//! A second connection of the same node replaces the first.
//!
//! The migration window: a node of a release before sealed uplinks answers with no ephemeral key, its signature over
//! the challenge alone. The central still accepts it, unsealed and logged at warn, so the node links and takes the
//! `upgrade` frame that moves it to the central's release; from then on it seals. A sealed answer stripped of its key
//! does not pass as a legacy one: the node signed the transcript, not the challenge. The window closes when the
//! central stops accepting the legacy answer.
//!
//! Each frame of the node's is taken once, by `seq`: the central takes the frames it has not seen, keeps the highest
//! `seq` up to which it took every one, and acknowledges through it after each frame; a frame it took already is
//! dropped and acknowledged again, an `id` it took with another `seq` refused with `replay`. That highest `seq` is saved
//! per node (`node_frames`) at each [`Links::flush`] and read back when the central starts: a restarted central's first
//! ack names it, as a reconnect's does. A saved value behind the last one taken is harmless: the node numbers what it
//! still holds from the ack (`uplink`'s rebase).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::future::{Future, pending};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::{Clock, Error};
use overlord_db::Db;
use overlord_node_proto::enroll::{
    CentralPublicKey, Challenge, ChallengeAnswer, ChallengeOffer, Handshake,
};
use overlord_node_proto::host_exec::{
    CAPABILITY_HOST_EXEC, HOST_EXEC_CONFIRM_S, HostExecAnswer, HostExecBody, HostExecCall,
    HostExecResultBody, host_exec_problem,
};
use overlord_node_proto::session::OwnerReviewRequest;
use overlord_node_proto::vault::{
    CAPABILITY_CREATE, CAPABILITY_UNLOCK, Provider, VaultAnswer, VaultBody, VaultCall, Via,
};
use overlord_node_proto::{
    AckBody, Body, CAPABILITY_OWNER_REVIEW, ErrorBody, ErrorCode, ExecBody, ExecMode, ExecModeBody,
    ExecModeResultBody, ExecResultBody, Frame, FrameId, HelloBody, LoadBody, MAJOR, NodeId,
    NodeUpgrade, NodeUpgradeState, OwnerReviewBody, SessionBody, UpgradeBody, decode,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::sync::{Notify, Semaphore, SemaphorePermit};

use super::approval::Approvals;
use super::channel::{CentralKey, Ephemeral, Side, sealed};
use super::mesh_relay::CentralMeshRelay;
use super::mirror::{TranscriptMirrors, Why};
use super::node_exec::{Answers, EXEC_ANSWER_GRACE, exec_problem};
use super::offline::ParkReason;
use super::placed::{
    EventTaken, PlacedSessions, PlacementCall, PlacementId, ReviewPlacement, StopAttempt,
};
use super::uplink::OWNER_REVIEW_FRAME_MAX_BYTES;
use super::wire::Wire;
use super::{enroll, registry};
use crate::rpc::owner_review;
use crate::rpc::supervisor::{BRIEF_PROMPT_TIMEOUT, COMMAND_TIMEOUT, READY_TIMEOUT};
use crate::vault::{CentralVault, CentralWindow};

/// A node whose last `load` is older than this is offline: three heartbeats missed.
pub const LOAD_STALE: Duration = Duration::from_secs(45);
/// How long the central waits for a node's answer to its challenge.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long a call waits for the node to acknowledge the central's frame.
pub const CALL_WITHIN: Duration = Duration::from_secs(30);
/// One start window: delivery, a cold child's ready frame, negotiation, filter, state, resume,
/// its fallback prompt, and the review's own state query and admission.
const REVIEW_START_WITHIN: Duration = Duration::from_secs(
    CALL_WITHIN.as_secs()
        + READY_TIMEOUT.as_secs()
        + 6 * COMMAND_TIMEOUT.as_secs()
        + BRIEF_PROMPT_TIMEOUT.as_secs(),
);
/// How many connections may wait in the challenge at once: past it, a new one is closed before anything is read, so
/// clients that never answer cannot pile up on the central.
pub const HANDSHAKES_MAX: usize = 16;
/// The longest challenge answer the central reads: a node id and a signature fit well within it.
pub const ANSWER_MAX_BYTES: usize = 1024;
/// How often the central reads a linked node's registry row: a node revoked by any path (the verb, another process
/// on the db) is cut and refused within it.
pub const LIVE_CHECK: Duration = Duration::from_secs(5);
/// How many frame ids of a node the central remembers, to refuse one replayed with another `seq`.
const RECENT_IDS: usize = 4096;
/// The largest message the central reads on an uplink: a frame carries at most one agent event, which the agent's
/// own rpc caps at 1 MiB, with room to spare.
pub const MESSAGE_MAX_BYTES: usize = 8 * 1024 * 1024;
/// How many of a node's frames the central holds taken past the first one missing, usually a reconnect's `hello`.
/// A known receipt gap is settled before hitting this bound; an actual missing sequence still closes the link.
pub const TAKEN_AHEAD_MAX: usize = 64;
/// At most one 64 KiB encoded frame on each of 16 links: at most 1 MiB of retained encoded payload.
const REVIEW_GAPS_MAX: usize = 16;
const REVIEW_RETRY_DELAY: Duration = Duration::from_millis(250);
const REVIEW_RETRY_WITHIN: Duration = Duration::from_secs(1);

/// Which of a node's frames the central took: every one up to `through`, and those it took past it.
#[derive(Debug, Default)]
struct Taken {
    through: u64,
    ahead: BTreeSet<u64>,
    /// The `through` its `node_frames` row holds.
    saved: u64,
}

/// How [`Taken`] classifies an incoming `seq` before it is consumed.
#[derive(Debug, PartialEq, Eq)]
enum Took {
    New,
    /// Taken already.
    Again,
    /// Past `through + 1` while [`TAKEN_AHEAD_MAX`] are held past it already: not taken.
    TooFarAhead,
}

impl Taken {
    fn classify(&self, seq: u64) -> Took {
        if seq <= self.through || self.ahead.contains(&seq) {
            Took::Again
        } else if seq > self.through.saturating_add(1) && self.ahead.len() >= TAKEN_AHEAD_MAX {
            Took::TooFarAhead
        } else {
            Took::New
        }
    }

    fn consume(&mut self, seq: u64) {
        if self.through.checked_add(1) != Some(seq) {
            self.ahead.insert(seq);
            return;
        }
        self.through = seq;
        while let Some(next) = self.through.checked_add(1)
            && self.ahead.remove(&next)
        {
            self.through = next;
        }
    }
}

/// The ids of a node's last frames, with their `seq`.
#[derive(Debug, Default)]
struct RecentIds {
    order: VecDeque<FrameId>,
    seq_of: HashMap<FrameId, u64>,
}

impl RecentIds {
    fn seq_of(&self, id: &FrameId) -> Option<u64> {
        self.seq_of.get(id).copied()
    }

    fn insert(&mut self, id: FrameId, seq: u64) {
        if self.order.len() == RECENT_IDS
            && let Some(old) = self.order.pop_front()
        {
            self.seq_of.remove(&old);
        }
        self.seq_of.insert(id.clone(), seq);
        self.order.push_back(id);
    }
}

/// A node's live connection.
#[derive(Debug)]
struct Conn {
    tx: UnboundedSender<String>,
    /// Which connection of the node it is: a replaced one stops at its next message.
    generation: u64,
    /// Notified to end the connection now: the node was revoked, or a newer connection replaced this one.
    closed: Arc<Notify>,
    sealed: bool,
    /// Negotiated anew on every connection; a restarted node may be on an older release.
    owner_review: bool,
}

/// One node as the central knows it.
#[derive(Debug, Default)]
struct NodeLink {
    name: String,
    conn: Option<Conn>,
    hello: Option<HelloBody>,
    /// Its last `load`, and when it came (epoch seconds).
    load: Option<(LoadBody, f64)>,
    taken: Taken,
    ids: RecentIds,
    /// The `seq` of the central's last frame to this node.
    sent: u64,
    /// The central's frames waiting for the node's `ack` or `error`, by `seq`; dropped with the connection.
    waiting: BTreeMap<u64, CallWaiter>,
    /// The last failed move it reported that the main session was told of, as `(version, detail)`: a node retries on
    /// every connection, so the same failure comes back with a new `at` after each reconnect and is told once. Cleared
    /// when the node's running release changes.
    told_failure: Option<(String, Option<String>)>,
    owner_reviews: BTreeMap<String, PendingOwnerReview>,
}

#[derive(Debug)]
struct CallWaiter {
    id: FrameId,
    frame_type: &'static str,
    stop: Option<StopReceipt>,
    answer: oneshot::Sender<Result<(), Error>>,
}

#[derive(Debug)]
struct StopReceipt {
    session: String,
    claim: PlacementId,
    attempt: StopAttempt,
}

/// Remove a call on cancellation, but never touch a replacement connection's waiter.
struct WaitingCall<'a> {
    links: &'a Links,
    node: &'a NodeId,
    generation: u64,
    seq: u64,
}

impl Drop for WaitingCall<'_> {
    fn drop(&mut self) {
        if let Some(link) = self.links.nodes().get_mut(self.node)
            && link
                .conn
                .as_ref()
                .is_some_and(|c| c.generation == self.generation)
        {
            link.waiting.remove(&self.seq);
        }
    }
}

#[derive(Debug)]
struct PendingOwnerReview {
    claim: PlacementId,
    start_frame: FrameId,
    run_id: String,
    request: OwnerReviewRequest,
    started: Option<oneshot::Sender<Result<(), Error>>>,
    /// Exhaustion is not proof or permission to dispatch a replacement on this incarnation.
    receipt_failed: bool,
}

struct ReviewReply {
    id: FrameId,
    seq: u64,
    body: OwnerReviewBody,
}

impl ReviewReply {
    fn completion(&self) -> Option<(&str, &str)> {
        if let OwnerReviewBody::Completed { owner, receipt } = &self.body {
            Some((owner, &receipt.run_id))
        } else {
            None
        }
    }
}

/// Owned by one receive loop. Disconnect drops the original receipt without consuming its sequence.
struct ReceiptGap<'a> {
    reply: ReviewReply,
    retry: Pin<Box<dyn Future<Output = ()> + Send>>,
    expires: Duration,
    _slot: SemaphorePermit<'a>,
}

/// A node's move to the central's release that failed, for the main session.
#[derive(Debug, Clone, PartialEq)]
pub struct UpgradeFailure {
    pub name: String,
    /// The release it runs still.
    pub running: Option<String>,
    pub upgrade: NodeUpgrade,
}

/// A change of a node's `nodes.exec` the settings asked for ([`Links::ask_exec_mode`]), and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecModeAsk {
    pub mode: ExecMode,
    /// None while the node has not answered; else its answer, or why none came.
    pub outcome: Option<Result<ExecModeResultBody, String>>,
}

/// A node as [`Links::live`] reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveNode {
    pub id: NodeId,
    pub name: String,
    /// Connected, with a `load` within [`LOAD_STALE`].
    pub online: bool,
    pub hello: Option<HelloBody>,
    pub load: Option<LoadBody>,
    /// When its last `load` came (epoch seconds).
    pub load_ts: Option<f64>,
    /// It runs the central's release, or has not said which it runs (not linked since the central started, or older
    /// than the self-upgrade). A node on another release takes no session until it moved.
    pub on_central_release: bool,
}

impl LiveNode {
    /// The release its last `hello` named.
    pub fn version(&self) -> Option<&str> {
        self.hello.as_ref().and_then(|h| h.version.as_deref())
    }

    /// Where its move to the central's release stands, as its last `load` said.
    pub fn upgrade(&self) -> Option<&NodeUpgrade> {
        self.load.as_ref().and_then(|l| l.upgrade.as_ref())
    }

    /// Its own `nodes.exec`, as its last `load` or `exec_mode_result` said; none from a node older than the exec mode.
    pub fn exec_mode(&self) -> Option<ExecMode> {
        self.load.as_ref().and_then(|l| l.exec_mode)
    }
}

/// The nodes' uplinks, shared by the API that accepts them and what sends them work.
pub struct Links {
    nodes: Mutex<BTreeMap<NodeId, NodeLink>>,
    clock: Arc<dyn Clock>,
    generations: Mutex<u64>,
    /// The sessions the central placed on the nodes, as their `event` frames report them.
    pub placed: PlacedSessions,
    /// The central's copies of those sessions' session files, which its panel reads.
    pub mirrors: TranscriptMirrors,
    /// The machine changes the nodes' sessions asked for, as cards for the user.
    pub approvals: Approvals,
    /// The direct commands sent to the nodes, each waiting for its `exec_result` ([`Links::exec`]).
    execs: Answers<ExecResultBody>,
    /// The commands sent to the vault nodes for their Macs, each waiting for its `host_exec_result`
    /// ([`Links::host_exec`]).
    host_execs: Answers<HostExecResultBody>,
    /// The changes of a node's `nodes.exec`, each waiting for its `exec_mode_result` ([`Links::set_exec_mode`]).
    exec_modes: Answers<ExecModeResultBody>,
    /// The last change of each node's `nodes.exec` asked from the settings, by node name ([`Links::ask_exec_mode`]).
    exec_mode_asks: Mutex<BTreeMap<String, ExecModeAsk>>,
    /// The vault windows the nodes hold, the calls waiting for their `vault_result` ([`Links::vault_call`]), and the
    /// cleaner every value handed out joins.
    pub vault: CentralVault,
    /// The sessions a move is under way for: one move of a session at a time, so two callers cannot both stop it and
    /// both start it again on different holders.
    moves: Mutex<BTreeSet<String>>,
    /// The transcript transfers the central runs now, by session: a node's `session` frames go to the sender its own
    /// transfer registered, with the node it runs against. A move is the only caller, one transfer per session at a
    /// time.
    transfers: Mutex<BTreeMap<String, (NodeId, UnboundedSender<SessionBody>)>>,
    /// The connections that have not answered their challenge yet.
    handshakes: Semaphore,
    receipt_gaps: Semaphore,
    /// Where the placements and the frames taken are kept.
    db: Arc<Mutex<Db>>,
    /// The `through` saved for each node that has not linked since the central started.
    restored: Mutex<BTreeMap<NodeId, u64>>,
    /// When the central started (epoch seconds): a node it has not heard from since counts from it.
    started: f64,
    /// The release the central runs, which every node follows ([`super::follow`]).
    release: String,
    /// The nodes' failed moves not yet told the main session ([`Links::take_upgrade_failures`]).
    upgrade_failures: Mutex<Vec<UpgradeFailure>>,
    /// Where the nodes' `irc` and `irc_result` frames go, once given ([`Links::set_mesh_relay`]).
    mesh_relay: OnceLock<Arc<CentralMeshRelay>>,
    /// The central's long-term key: it signs each sealed handshake, and its public half rides in each enrollment reply.
    central_key: Arc<CentralKey>,
    /// Where a test keeps every message of each connection in clear once its channel opened ([`Links::record_frames`]).
    #[cfg(test)]
    recorded: OnceLock<Arc<Mutex<Vec<String>>>>,
}

impl fmt::Debug for Links {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Links").finish_non_exhaustive()
    }
}

/// A move under way, as [`Links::begin_move`] claims it: dropping it lets the next one start.
#[derive(Debug)]
pub struct Moving<'a> {
    links: &'a Links,
    session: String,
}

impl Drop for Moving<'_> {
    fn drop(&mut self) {
        self.links.end_move(&self.session);
    }
}

/// Why a frame is refused: an `error` frame's body.
fn refusal(code: ErrorCode, of: Option<FrameId>, detail: impl Into<String>) -> ErrorBody {
    ErrorBody {
        code,
        of,
        majors: if code == ErrorCode::VersionUnsupported {
            vec![MAJOR]
        } else {
            Vec::new()
        },
        detail: detail.into(),
    }
}

/// A node whose answer to the challenge the central accepted.
struct Checked {
    node: NodeId,
    name: String,
    /// The sealed handshake it answered; `None` for a legacy node's unsealed answer.
    sealed: Option<Handshake>,
}

/// What one message of a connected node asks of its connection.
enum Next {
    Go,
    /// Close the connection.
    Close,
}

impl Links {
    /// The uplinks of a central that just started: no node connected yet, and the placements and frames taken that
    /// `db` kept, which it keeps from now on; its copies of the node sessions' files under `transcripts`
    /// (`StateDir::node_transcripts_dir`); its handshakes signed with `central_key` (`StateDir::central_key_file`).
    pub fn new(
        clock: Arc<dyn Clock>,
        db: Arc<Mutex<Db>>,
        transcripts: std::path::PathBuf,
        central_key: Arc<CentralKey>,
    ) -> Result<Arc<Links>, Error> {
        Links::of_release(clock, db, transcripts, central_key, crate::build::RELEASE)
    }

    /// [`Links::new`] for a central running `release`.
    pub fn of_release(
        clock: Arc<dyn Clock>,
        db: Arc<Mutex<Db>>,
        transcripts: std::path::PathBuf,
        central_key: Arc<CentralKey>,
        release: &str,
    ) -> Result<Arc<Links>, Error> {
        let placed = PlacedSessions::load(Arc::clone(&db))?;
        let restored = {
            let db = crate::locks::lock(&db);
            frames_taken(&db)?
        };
        let started = clock.now();
        Ok(Arc::new(Links {
            nodes: Mutex::new(BTreeMap::new()),
            clock,
            generations: Mutex::new(0),
            placed,
            mirrors: TranscriptMirrors::new(transcripts),
            approvals: Approvals::default(),
            execs: Answers::default(),
            host_execs: Answers::default(),
            exec_modes: Answers::default(),
            exec_mode_asks: Mutex::new(BTreeMap::new()),
            vault: CentralVault::new(),
            moves: Mutex::new(BTreeSet::new()),
            transfers: Mutex::new(BTreeMap::new()),
            handshakes: Semaphore::new(HANDSHAKES_MAX),
            receipt_gaps: Semaphore::new(REVIEW_GAPS_MAX),
            db,
            restored: Mutex::new(restored),
            started,
            release: release.to_owned(),
            upgrade_failures: Mutex::new(Vec::new()),
            mesh_relay: OnceLock::new(),
            central_key,
            #[cfg(test)]
            recorded: OnceLock::new(),
        }))
    }

    /// Keep in `into` every message of every connection from now on, both ways, as the two ends read it: after the
    /// sealed channel opened them, so a test sees the frames that crossed sealed. Set once; a second is ignored.
    #[cfg(test)]
    pub fn record_frames(&self, into: Arc<Mutex<Vec<String>>>) {
        let _ = self.recorded.set(into);
    }

    /// The central's long-term public key, which its nodes pin.
    pub fn central_key(&self) -> &CentralPublicKey {
        self.central_key.public()
    }

    /// The central's current wall time, for recording placement transitions.
    pub(crate) fn now(&self) -> f64 {
        self.clock.now()
    }

    /// Give the links the central's end of the mesh bridge: the nodes' `irc` and `irc_result` frames go to it from
    /// now on. Set once; a second is ignored.
    pub fn set_mesh_relay(&self, relay: Arc<CentralMeshRelay>) {
        let _ = self.mesh_relay.set(relay);
    }

    /// Send `body` to `node` without waiting for it to take it: false when the node is not connected.
    pub fn send_frame(&self, node: &NodeId, body: Body) -> bool {
        let mut nodes = self.nodes();
        nodes
            .get_mut(node)
            .is_some_and(|link| self.send_on(link, node, body).is_some())
    }

    /// The release the central runs.
    pub fn release(&self) -> &str {
        &self.release
    }

    /// The nodes' failed moves to the central's release reported since the last take, each once.
    pub fn take_upgrade_failures(&self) -> Vec<UpgradeFailure> {
        std::mem::take(&mut *crate::locks::lock(&self.upgrade_failures))
    }

    /// [`Links::new`] on a fresh in-memory db of its own, with a fresh central key: for a test that does not read the
    /// placements back. Its copies of the node sessions' files go to a directory of this process's that no test reads.
    ///
    /// # Panics
    ///
    /// Never: a fresh test db holds nothing to misread, and a fresh key is always made.
    #[cfg(test)]
    pub fn on_testdb(clock: Arc<dyn Clock>) -> Arc<Links> {
        #[allow(
            clippy::expect_used,
            reason = "a fresh test db holds nothing to misread"
        )]
        Links::new(
            clock,
            Arc::new(Mutex::new(overlord_db::testdb())),
            std::env::temp_dir().join(format!(
                "overlord-test-node-transcripts-{}",
                std::process::id()
            )),
            Arc::new(CentralKey::generate().expect("a fresh key is made")),
        )
        .expect("an empty db loads")
    }

    /// `tail` to `node` over `link` for each `(session, file)`, when the node's `hello` takes it.
    fn ask_tails(
        &self,
        link: &mut NodeLink,
        node: &NodeId,
        files: Vec<(String, String)>,
        why: Why,
    ) {
        if link
            .hello
            .as_ref()
            .is_none_or(|h| h.caps.transcript_tail < 1)
        {
            return;
        }
        for (session, file) in files {
            if let Some(tail) = self.mirrors.ask(node, &session, &file, why) {
                self.send_on(link, node, Body::Tail(tail));
            }
        }
    }

    /// When the central started (epoch seconds).
    pub fn started(&self) -> f64 {
        self.started
    }

    /// The db the placements are kept in: overlordd's, which holds the node registry and the replicas' leases too.
    pub fn db(&self) -> Arc<Mutex<Db>> {
        Arc::clone(&self.db)
    }

    /// Save what the db does not hold yet: each node's highest `seq` taken in order, and each placed session's last
    /// event `seq`.
    pub fn flush(&self) {
        self.placed.flush_events_through();
        let mut nodes = self.nodes();
        let behind: Vec<(NodeId, u64)> = nodes
            .iter()
            .filter(|(_, link)| link.taken.through != link.taken.saved)
            .map(|(id, link)| (id.clone(), link.taken.through))
            .collect();
        if behind.is_empty() {
            return;
        }
        let db = crate::locks::lock(&self.db);
        let saved = db.tx(|conn| -> Result<(), Error> {
            let mut stmt = conn.prepare(
                "INSERT OR REPLACE INTO node_frames (node, taken_through) VALUES (?, ?)",
            )?;
            for (node, through) in &behind {
                stmt.execute(rusqlite::params![
                    node.0,
                    i64::try_from(*through).unwrap_or(i64::MAX)
                ])?;
            }
            Ok(())
        });
        drop(db);
        match saved {
            Ok(()) => {
                for (node, through) in behind {
                    if let Some(link) = nodes.get_mut(&node) {
                        link.taken.saved = through;
                    }
                }
            }
            Err(e) => tracing::warn!("nodes: the frames taken not saved: {}", e.message()),
        }
    }

    fn nodes(&self) -> MutexGuard<'_, BTreeMap<NodeId, NodeLink>> {
        crate::locks::lock(&self.nodes)
    }

    fn next_generation(&self) -> u64 {
        let mut generation = crate::locks::lock(&self.generations);
        *generation += 1;
        *generation
    }

    fn new_frame_id(&self) -> FrameId {
        let random: [u8; 10] = crate::digest::random_bytes(10)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .unwrap_or_default();
        FrameId(crate::vigie::outbox::ulid(self.clock.now(), &random))
    }

    /// `body` as the central's next frame to `node`, sent on `tx`: its frame. Under the nodes' lock, so frames leave
    /// in `seq` order.
    fn send_on(&self, link: &mut NodeLink, node: &NodeId, body: Body) -> Option<Frame> {
        let conn = link.conn.as_ref()?;
        link.sent += 1;
        let frame = Frame::new(self.new_frame_id(), link.sent, node.clone(), body);
        let text = serde_json::to_string(&frame).ok()?;
        conn.tx.send(text).ok()?;
        Some(frame)
    }

    /// Every node that connected since the central started, by id.
    pub fn live(&self) -> Vec<LiveNode> {
        let now = self.clock.now();
        self.nodes()
            .iter()
            .map(|(id, link)| {
                let load_ts = link.load.as_ref().map(|(_, ts)| *ts);
                LiveNode {
                    id: id.clone(),
                    name: link.name.clone(),
                    online: link.conn.is_some()
                        && load_ts.is_some_and(|ts| now - ts <= LOAD_STALE.as_secs_f64()),
                    hello: link.hello.clone(),
                    load: link.load.as_ref().map(|(load, _)| load.clone()),
                    load_ts,
                    on_central_release: link
                        .hello
                        .as_ref()
                        .and_then(|h| h.version.as_deref())
                        .is_none_or(|v| v == self.release),
                }
            })
            .collect()
    }

    /// The node named `name`, when it connected since the central started. A name is one live node's
    /// ([`registry`]): a revoked node's link is dropped ([`Links::unlink`]), and a node of the same name linking
    /// drops any other of that name.
    pub fn node_named(&self, name: &str) -> Option<LiveNode> {
        self.live().into_iter().find(|node| node.name == name)
    }

    /// Forget `node` and cut its connection now: it was revoked. Every session placed on it is parked for good
    /// ([`super::offline`]); its calls waiting for an answer fail `node_unavailable`; its next connection is refused at
    /// the challenge, its keys being gone.
    pub fn unlink(&self, node: &NodeId) {
        let link = self.nodes().remove(node);
        let restored = crate::locks::lock(&self.restored).remove(node);
        if let Some(conn) = link.as_ref().and_then(|link| link.conn.as_ref()) {
            conn.closed.notify_one();
        }
        if link.is_some() || restored.is_some() {
            let forgot = crate::locks::lock(&self.db)
                .conn()
                .execute("DELETE FROM node_frames WHERE node=?", [&node.0]);
            if let Err(e) = forgot {
                tracing::warn!("node {}: its frames taken not forgotten: {e}", node.0);
            }
        }
        // A node revoked while the central was down has no link, but may have placed sessions.
        let parked = self
            .placed
            .park_node(node, ParkReason::Revoked, self.clock.now());
        self.approvals.forget_node(node);
        self.execs.forget_node(node);
        self.host_execs.forget_node(node);
        self.exec_modes.forget_node(node);
        self.vault.forget_node(node);
        if link.is_some() || !parked.is_empty() {
            tracing::info!("node {} unlinked: revoked", node.0);
        }
        // A node that left is a fact the `nodes` and `waits` passes weigh (a wait on `node:<name>` is released, its
        // sessions parked): they run now instead of at the round's own wait.
        crate::daemon::events::publish(
            &crate::locks::lock(&self.db),
            crate::daemon::events::DaemonEvent::NodeMoved,
        );
    }

    /// Send `body` to `node` and wait for the node to take it: `Ok` once it acknowledged the frame (it took it; what
    /// running it does comes back as events), a refusal when it refused the frame (`error` naming it),
    /// `node_unavailable` when it is not connected, drops the connection first, or does not answer within
    /// [`CALL_WITHIN`].
    pub async fn call(&self, node: &NodeId, body: Body) -> Result<(), Error> {
        self.call_recorded(node, body, |_| {}).await
    }

    /// [`Links::call`], with `sent` told the frame's id once it left: what an `error` naming it later answers.
    pub async fn call_recorded(
        &self,
        node: &NodeId,
        body: Body,
        sent: impl FnOnce(&FrameId),
    ) -> Result<(), Error> {
        self.call_frame(node, body, sent, None).await
    }

    /// Enqueue a node stop or spawn only while its exact placement owns the name.
    pub(crate) async fn call_placed(
        &self,
        node: &NodeId,
        session: &str,
        claim: PlacementId,
        operation: PlacementCall,
        body: Body,
    ) -> Result<(), Error> {
        self.call_frame(node, body, |_| {}, Some((session, claim, operation)))
            .await
    }

    async fn call_frame(
        &self,
        node: &NodeId,
        body: Body,
        sent: impl FnOnce(&FrameId),
        placement: Option<(&str, PlacementId, PlacementCall)>,
    ) -> Result<(), Error> {
        let t = body.frame_type().as_str();
        let unavailable =
            |why: &str| Error::Unavailable(format!("node_unavailable: node {}: {why}", node.0));
        let (waiter, mut answer) = {
            let mut nodes = self.nodes();
            let link = nodes
                .get_mut(node)
                .ok_or_else(|| unavailable("not connected"))?;
            let generation = link
                .conn
                .as_ref()
                .ok_or_else(|| unavailable("not connected"))?
                .generation;
            let enqueue = || {
                self.send_on(link, node, body)
                    .ok_or_else(|| unavailable("its connection closed"))
            };
            // Incoming status takes these same locks in the same order. Nothing awaits under either one.
            let (frame, stop) = match placement {
                Some((session, claim, PlacementCall::Stop(attempt))) => (
                    self.placed.with_stop(session, claim, attempt, enqueue)?,
                    Some(StopReceipt {
                        session: session.to_owned(),
                        claim,
                        attempt,
                    }),
                ),
                Some((session, claim, PlacementCall::Spawn)) => {
                    (self.placed.with_spawn(session, claim, enqueue)?, None)
                }
                None => (enqueue()?, None),
            };
            sent(&frame.id);
            let (tx, rx) = oneshot::channel();
            link.waiting.insert(
                frame.seq,
                CallWaiter {
                    id: frame.id,
                    frame_type: t,
                    stop,
                    answer: tx,
                },
            );
            (
                WaitingCall {
                    links: self,
                    node,
                    generation,
                    seq: frame.seq,
                },
                rx,
            )
        };
        tokio::select! {
            biased;
            answered = &mut answer => answered.unwrap_or_else(|_| Err(Error::Unanswered(format!(
                "node_unavailable: node {}: its connection dropped before it took the {t}",
                node.0
            )))),
            () = self.clock.sleep(CALL_WITHIN) => {
                // Serialize timeout with ACK application. If the ACK won, it already sent its result.
                drop(waiter);
                answer.try_recv().unwrap_or_else(|_| Err(Error::Unanswered(format!(
                    "node_unavailable: node {}: no answer to the {t} within {} s",
                    node.0,
                    CALL_WITHIN.as_secs()
                ))))
            }
        }
    }

    pub(crate) async fn owner_review(
        &self,
        node: &NodeId,
        owner: &str,
        claim: PlacementId,
        request: &OwnerReviewRequest,
    ) -> Result<String, Error> {
        owner_review::validate_review_method(request.method)?;
        let run_id = owner_review::new_run_id()?;
        let expires_at =
            Duration::try_from_secs_f64(self.clock.now() + REVIEW_START_WITHIN.as_secs_f64())
                .map_err(Error::internal)?;
        let expires_at_ms = u64::try_from(expires_at.as_millis()).map_err(Error::internal)?;
        let wait = self.clock.sleep(REVIEW_START_WITHIN);
        let (started, answer) = oneshot::channel();
        {
            let mut nodes = self.nodes();
            let link = nodes
                .get_mut(node)
                .filter(|link| link.conn.as_ref().is_some_and(|conn| conn.sealed))
                .ok_or_else(|| {
                    Error::Unavailable(format!("node {} has no sealed uplink", node.0))
                })?;
            if !link.conn.as_ref().is_some_and(|conn| conn.owner_review) {
                return Err(Error::refused(format!(
                    "node {} does not support owner review receipts",
                    link.name
                )));
            }
            self.placed
                .with_owner_review(owner, claim, node, ReviewPlacement::Start, || {
                    if link
                        .owner_reviews
                        .get(owner)
                        .is_some_and(|pending| pending.claim == claim)
                    {
                        return Err(Error::refused(format!(
                            "rpc {owner}: an owner review is already admitted or awaiting an answer"
                        )));
                    }
                    crate::merge::slots::admit_owner_review(
                        &crate::locks::lock(&self.db),
                        owner,
                        request,
                        &run_id,
                        self.clock.now(),
                    )?;
                    let start = self
                        .send_on(
                            link,
                            node,
                            Body::OwnerReview(OwnerReviewBody::Start {
                                owner: owner.to_owned(),
                                run_id: run_id.clone(),
                                request: request.clone(),
                                expires_at_ms,
                            }),
                        )
                        .ok_or_else(|| {
                            Error::Unavailable(format!("node {} disconnected", node.0))
                        })?;
                    link.owner_reviews.insert(
                        owner.to_owned(),
                        PendingOwnerReview {
                            claim,
                            start_frame: start.id,
                            run_id: run_id.clone(),
                            request: request.clone(),
                            started: Some(started),
                            receipt_failed: false,
                        },
                    );
                    Ok(())
                })?;
        }
        // Expiry ends this call, not the admission. A node may have dispatched before expiry
        // and be disconnected while it holds the acknowledgment or its native completion.
        tokio::select! {
            biased;
            result = answer => result.unwrap_or_else(|_| Err(Error::Unanswered(format!("rpc {owner}: remote owner review admission ended")))),
            () = wait => {
                Err(Error::Unanswered(format!("rpc {owner}: no remote owner review acknowledgment; it may have started")))
            }
        }.map(|()| run_id)
    }

    fn receive_review<'a>(
        &'a self,
        node: &NodeId,
        link: &mut NodeLink,
        reply: ReviewReply,
        encoded_size: usize,
        gap: &mut Option<ReceiptGap<'a>>,
    ) {
        // A re-sequenced copy of a held completion cannot displace the original or reset its timer.
        let duplicate = reply.completion().is_some_and(|completion| {
            gap.as_ref().and_then(|gap| gap.reply.completion()) == Some(completion)
        });
        if !duplicate && link.conn.as_ref().is_some_and(|conn| conn.sealed) {
            if encoded_size > OWNER_REVIEW_FRAME_MAX_BYTES {
                self.fail_review_ingestion(link, node, &reply, "review frame too large", None);
            } else if let Err(error) = self.review_answer(node, link, &reply.body) {
                if gap.is_none()
                    && reply.seq == link.taken.through.saturating_add(1)
                    && let Ok(slot) = self.receipt_gaps.try_acquire()
                {
                    *gap = Some(ReceiptGap {
                        reply,
                        expires: self.clock.monotonic().saturating_add(REVIEW_RETRY_WITHIN),
                        retry: self.clock.sleep(REVIEW_RETRY_DELAY),
                        _slot: slot,
                    });
                    let through = link.taken.through;
                    self.send_on(link, node, Body::Ack(AckBody { through }));
                    return;
                }
                self.fail_review_ingestion(
                    link,
                    node,
                    &reply,
                    "no retry gap available",
                    Some(&error),
                );
            }
        }
        link.taken.consume(reply.seq);
        link.ids.insert(reply.id, reply.seq);
        let through = link.taken.through;
        self.send_on(link, node, Body::Ack(AckBody { through }));
    }

    /// A transient failure leaves the pending run unchanged for a bounded retry or reconnect replay.
    fn review_answer(
        &self,
        node: &NodeId,
        link: &mut NodeLink,
        body: &OwnerReviewBody,
    ) -> Result<(), Error> {
        let (owner, run_id) = match body {
            OwnerReviewBody::Started { owner, run_id }
            | OwnerReviewBody::Refused { owner, run_id, .. } => (owner, run_id),
            OwnerReviewBody::Completed { owner, receipt } => (owner, &receipt.run_id),
            OwnerReviewBody::Start { .. } => return Ok(()),
        };
        let Some(pending) = link
            .owner_reviews
            .get_mut(owner)
            .filter(|pending| pending.run_id == *run_id && !pending.receipt_failed)
        else {
            return Ok(());
        };
        let phase = if matches!(body, OwnerReviewBody::Completed { .. }) {
            ReviewPlacement::Receipt
        } else {
            ReviewPlacement::Reply
        };
        let result =
            self.placed
                .with_owner_review(owner, pending.claim, node, phase, || match body {
                    OwnerReviewBody::Started { .. } | OwnerReviewBody::Start { .. } => Ok(()),
                    OwnerReviewBody::Refused { detail, .. } => Err(Error::refused(detail.clone())),
                    OwnerReviewBody::Completed { receipt, .. } => owner_review::try_save_node(
                        &self.db,
                        owner,
                        &pending.request,
                        receipt,
                        self.clock.now(),
                    ),
                });
        if let Err(error @ Error::Internal(_)) = result {
            return Err(error);
        }
        let keep = matches!(body, OwnerReviewBody::Started { .. }) && result.is_ok();
        if let Some(started) = pending.started.take() {
            let _ = started.send(result);
        } else if let Err(error) = result {
            tracing::warn!(
                "node {}: owner review receipt for {owner} not accepted: {error}",
                link.name
            );
        }
        if !keep {
            link.owner_reviews.remove(owner);
        }
        Ok(())
    }

    fn fail_review_ingestion(
        &self,
        link: &mut NodeLink,
        node: &NodeId,
        reply: &ReviewReply,
        reason: &str,
        error: Option<&Error>,
    ) {
        if let Some((owner, run_id)) = reply.completion() {
            tracing::warn!(
                node = %node.0, %owner, %run_id, frame_id = %reply.id.0, %reason,
                storage_error = ?error.map(Error::message),
                "owner_review_ingestion_failed"
            );
            if let Some(pending) = link.owner_reviews.get_mut(owner)
                && pending.run_id == run_id
            {
                pending.receipt_failed = true;
                if let Some(started) = pending.started.take() {
                    let _ = started.send(Err(Error::internal(format!(
                        "owner review {run_id} receipt ingestion failed: {reason}"
                    ))));
                }
            }
        }
        self.send_on(
            link,
            node,
            Body::Error(refusal(
                ErrorCode::OpFailed,
                Some(reply.id.clone()),
                format!("owner review receipt ingestion failed: {reason}"),
            )),
        );
    }

    fn retry_review(&self, node: &NodeId, generation: u64, gap: ReceiptGap<'_>) {
        let mut nodes = self.nodes();
        let Some(link) = nodes.get_mut(node).filter(|link| {
            link.conn
                .as_ref()
                .is_some_and(|c| c.generation == generation)
        }) else {
            return;
        };
        if self.clock.monotonic() >= gap.expires {
            self.fail_review_ingestion(link, node, &gap.reply, "retry deadline elapsed", None);
        } else if let Err(error) = self.review_answer(node, link, &gap.reply.body) {
            self.fail_review_ingestion(
                link,
                node,
                &gap.reply,
                "storage still unavailable",
                Some(&error),
            );
        }
        link.taken.consume(gap.reply.seq);
        link.ids.insert(gap.reply.id, gap.reply.seq);
        let through = link.taken.through;
        self.send_on(link, node, Body::Ack(AckBody { through }));
    }

    /// Run `exec` on the node named `node` and wait for how it ended: its `exec_result`, the frame's `request` a fresh
    /// id (whatever the caller put there). Refused before anything is sent for a command [`exec_problem`] names, a node
    /// that is not online, and a node whose `hello` lacks `caps.exec` (an overlordd older than it, which would refuse
    /// the frame's `t`); refused when the node refuses the frame. Unanswered when the node took it but its answer did
    /// not come within its `timeout_s` and [`EXEC_ANSWER_GRACE`]: the command may still have run.
    pub async fn exec(&self, node: &str, mut exec: ExecBody) -> Result<ExecResultBody, Error> {
        if let Some(problem) = exec_problem(&exec) {
            return Err(Error::refused(problem));
        }
        let Some(live) = self.node_named(node).filter(|n| n.online) else {
            return Err(Error::Unavailable(format!(
                "node_unavailable: node {node} is not online: `overlord node list` shows the nodes and their state"
            )));
        };
        if live.hello.as_ref().map_or(0, |hello| hello.caps.exec) == 0 {
            return Err(Error::refused(format!(
                "node {node} runs an overlordd that takes no direct command (its hello names no caps.exec): update \
                 overlord on that node, then run it again"
            )));
        }
        exec.request = self.new_frame_id().0;
        let request = exec.request.clone();
        let within = Duration::from_secs(u64::from(exec.timeout_s)) + EXEC_ANSWER_GRACE;
        let answer = self.execs.wait(&live.id, &request);
        if let Err(e) = self.call(&live.id, Body::Exec(exec)).await {
            self.execs.forget(&request);
            return Err(e);
        }
        tokio::select! {
            answered = answer => answered.map_err(|_| Error::Unanswered(format!(
                "node_unavailable: node {node} was revoked before it answered exec {request}"
            ))),
            () = self.clock.sleep(within) => {
                self.execs.forget(&request);
                Err(Error::Unanswered(format!(
                    "node {node} took exec {request} and did not answer within {} s: the command may have run",
                    within.as_secs()
                )))
            }
        }
    }

    /// Ask the vault node named `node` `call` on its Mac itself and wait for its `host_exec_result`: the command's end,
    /// or why nothing ran. Refused before anything is sent for a command [`host_exec_problem`] names, a node that is
    /// not online, and one whose last `load` does not advertise [`CAPABILITY_HOST_EXEC`] (a node that runs sessions
    /// never does: only a vault node, which holds the helper's vault token). Unanswered when the node took it but its
    /// answer did not come within the Mac's confirm, the command's `timeout_s` and [`EXEC_ANSWER_GRACE`]: the command
    /// may still have run.
    pub async fn host_exec(&self, node: &str, call: HostExecCall) -> Result<HostExecAnswer, Error> {
        let timeout_s = match &call {
            HostExecCall::Run {
                argv,
                cwd,
                timeout_s,
                ..
            } => {
                if let Some(problem) = host_exec_problem(argv, cwd.as_deref(), *timeout_s) {
                    return Err(Error::refused(problem));
                }
                *timeout_s
            }
            HostExecCall::Lock { .. } => 0,
        };
        let Some(live) = self.node_named(node).filter(|n| n.online) else {
            return Err(Error::Unavailable(format!(
                "node_unavailable: node {node} is not online: `overlord node list` shows the nodes and their state"
            )));
        };
        let advertises = live
            .load
            .as_ref()
            .is_some_and(|load| load.capabilities.iter().any(|c| c == CAPABILITY_HOST_EXEC));
        if !advertises {
            return Err(Error::refused(format!(
                "node {node} does not advertise {CAPABILITY_HOST_EXEC}: only a Mac's vault node (e.g. \
                 loup-laptop-vault) runs commands on its Mac, once its helper has host-exec and the Mac's \
                 OVERLORD_MAC_HOST_EXEC is not off; `overlord node list` shows each node's capabilities"
            )));
        }
        let request = self.new_frame_id().0;
        let within = Duration::from_secs(u64::from(HOST_EXEC_CONFIRM_S) + u64::from(timeout_s))
            + EXEC_ANSWER_GRACE;
        let answer = self.host_execs.wait(&live.id, &request);
        let body = Body::HostExec(HostExecBody {
            request: request.clone(),
            call,
        });
        if let Err(e) = self.call(&live.id, body).await {
            self.host_execs.forget(&request);
            return Err(e);
        }
        tokio::select! {
            answered = answer => answered.map(|result| result.answer).map_err(|_| Error::Unanswered(format!(
                "node_unavailable: node {node} was revoked before it answered host_exec {request}"
            ))),
            () = self.clock.sleep(within) => {
                self.host_execs.forget(&request);
                Err(Error::Unanswered(format!(
                    "node {node} took host_exec {request} and did not answer within {} s: the command may have run",
                    within.as_secs()
                )))
            }
        }
    }

    /// Ask the node named `node` to set its own `nodes.exec` to `mode`, and wait for its `exec_mode_result`: the mode it
    /// holds then, and why it did not take `mode` when it did not (its user denied it there). Refused before anything
    /// is sent for a node that is not online or whose `hello` lacks `caps.exec_mode`; unanswered past
    /// [`EXEC_ANSWER_GRACE`] (the node's confirm and the way back).
    pub async fn set_exec_mode(
        &self,
        node: &str,
        mode: ExecMode,
    ) -> Result<ExecModeResultBody, Error> {
        let live = self.exec_mode_node(node)?;
        let request = self.new_frame_id().0;
        let answer = self.exec_modes.wait(&live.id, &request);
        let change = ExecModeBody {
            request: request.clone(),
            mode,
        };
        if let Err(e) = self.call(&live.id, Body::ExecMode(change)).await {
            self.exec_modes.forget(&request);
            return Err(e);
        }
        let within = EXEC_ANSWER_GRACE;
        tokio::select! {
            answered = answer => answered.map_err(|_| Error::Unanswered(format!(
                "node_unavailable: node {node} was revoked before it answered exec_mode {request}"
            ))),
            () = self.clock.sleep(within) => {
                self.exec_modes.forget(&request);
                Err(Error::Unanswered(format!(
                    "node {node} took exec_mode {request} and did not answer within {} s: its nodes.exec may have \
                     changed; `overlord node list` shows it once the node reports",
                    within.as_secs()
                )))
            }
        }
    }

    /// Ask the node named `node` for `mode` ([`Links::set_exec_mode`]) without waiting past `wait` for its answer: a
    /// change that needs the node's user to approve it there answers once they do, and [`Links::exec_mode_ask`] says
    /// how it went meanwhile. Refused at once for a node that is not online or takes no `exec_mode`, and outside a
    /// tokio runtime (overlordd's verbs and API run in one).
    pub fn ask_exec_mode(
        self: &Arc<Self>,
        node: &str,
        mode: ExecMode,
        wait: Duration,
    ) -> Result<(), Error> {
        self.exec_mode_node(node)?;
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| {
            Error::internal(
                "a node's exec mode is asked from overlordd's runtime, and this thread has none",
            )
        })?;
        crate::locks::lock(&self.exec_mode_asks).insert(
            node.to_owned(),
            ExecModeAsk {
                mode,
                outcome: None,
            },
        );
        let (done, answered) = std::sync::mpsc::channel();
        let (links, name) = (Arc::clone(self), node.to_owned());
        runtime.spawn(async move {
            let outcome = links
                .set_exec_mode(&name, mode)
                .await
                .map_err(|e| e.message().to_owned());
            let mut asks = crate::locks::lock(&links.exec_mode_asks);
            if let Some(ask) = asks.get_mut(&name).filter(|ask| ask.mode == mode) {
                ask.outcome = Some(outcome);
            }
            drop(asks);
            let _ = done.send(());
        });
        let _ = answered.recv_timeout(wait);
        Ok(())
    }

    /// The node named `node`, online and taking `exec_mode`: refused otherwise, naming why.
    fn exec_mode_node(&self, node: &str) -> Result<LiveNode, Error> {
        let live = self.node_named(node).filter(|n| n.online).ok_or_else(|| {
            Error::Unavailable(format!(
                "node_unavailable: node {node} is not online: its nodes.exec changes only while it is"
            ))
        })?;
        if live.hello.as_ref().map_or(0, |hello| hello.caps.exec_mode) == 0 {
            return Err(Error::refused(format!(
                "node {node} runs an overlordd that takes no exec mode change (its hello names no caps.exec_mode): \
                 update overlord on that node, or set nodes.exec in its own overlordd.json"
            )));
        }
        Ok(live)
    }

    /// The last change of `node`'s `nodes.exec` the settings asked for, and how it went.
    pub fn exec_mode_ask(&self, node: &str) -> Option<ExecModeAsk> {
        crate::locks::lock(&self.exec_mode_asks).get(node).cloned()
    }

    /// Every unlock window open now on a node that is online now: a window of a node whose link dropped is closed for
    /// new reads (its next link's `load` says it again).
    pub fn vault_windows(&self) -> Vec<CentralWindow> {
        let online: Vec<NodeId> = self
            .live()
            .into_iter()
            .filter(|n| n.online)
            .map(|n| n.id)
            .collect();
        self.vault
            .windows(self.clock.now())
            .into_iter()
            .filter(|w| online.contains(&w.node))
            .collect()
    }

    /// The window a read of `provider` goes through: of the online nodes' open windows of it, one a node opened by
    /// itself (Touch ID or its password sheet) first, then one an SSH login opened; then by node id.
    pub fn window_node(&self, provider: Provider) -> Option<CentralWindow> {
        let mut open: Vec<CentralWindow> = self
            .vault_windows()
            .into_iter()
            .filter(|w| w.info.provider == provider)
            .collect();
        open.sort_by(|a, b| {
            let ssh = |w: &CentralWindow| w.info.via == Via::Ssh;
            ssh(a).cmp(&ssh(b)).then_with(|| a.node.cmp(&b.node))
        });
        open.into_iter().next()
    }

    /// Ask `node` `call` and wait for its `vault_result`, at most `within` (the node's taking of the frame included).
    /// Refused before anything is sent for a node that is not online, a node whose last `load` does not advertise
    /// [`CAPABILITY_UNLOCK`] (`node_too_old`), a `read` whose refs are not all of one provider, and a node whose last
    /// `load` does not advertise the provider's capability; refused when the node refuses the frame. Unanswered, naming
    /// the node and the seconds, when no answer came in time: an `unlock` may still open (the node's next `load`
    /// reports it).
    pub async fn vault_call(
        &self,
        node: &NodeId,
        call: VaultCall,
        within: Duration,
    ) -> Result<VaultAnswer, Error> {
        let Some(live) = self.live().into_iter().find(|n| n.id == *node) else {
            return Err(Error::Unavailable(format!(
                "node_unavailable: node {} is not linked: `overlord node list` shows the nodes and their state",
                node.0
            )));
        };
        let name = live.name.clone();
        if !live.online {
            return Err(Error::Unavailable(format!(
                "node_unavailable: node {name} is not online: `overlord node list` shows the nodes and their state"
            )));
        }
        let capabilities = live
            .load
            .as_ref()
            .map_or(&[][..], |load| load.capabilities.as_slice());
        if !capabilities.iter().any(|c| c == CAPABILITY_UNLOCK) {
            return Err(Error::refused(format!(
                "node_too_old: node {name} does not advertise {CAPABILITY_UNLOCK}, so it opens no unlock window: \
                 upgrade overlord on {name} and restart its vault service, then ask again"
            )));
        }
        if matches!(call, VaultCall::Create { .. })
            && !capabilities.iter().any(|c| c == CAPABILITY_CREATE)
        {
            return Err(Error::refused(format!(
                "node_too_old: node {name} does not advertise {CAPABILITY_CREATE}, so it creates no item: upgrade \
                 overlord on the central and on the Mac ({name}'s helper draws the approval), then ask again"
            )));
        }
        let provider = vault_provider(&name, &call)?;
        if !crate::vault::route::capable_of(&live).contains(&provider) {
            return Err(Error::refused(format!(
                "node {name} does not advertise {}: its vault is not available now",
                provider.capability()
            )));
        }
        let request = self.new_frame_id().0;
        let answer = self.vault.wait(node, &request);
        let exchange = async {
            self.call(
                node,
                Body::Vault(VaultBody {
                    request: request.clone(),
                    call,
                }),
            )
            .await?;
            answer.await.map_err(|_| {
                Error::Unanswered(format!(
                    "node_unavailable: node {name} was revoked before it answered vault {request}"
                ))
            })
        };
        let answered = tokio::select! {
            answered = exchange => answered,
            () = self.clock.sleep(within) => Err(Error::Unanswered(format!(
                "no answer from node {name} to vault {request} within {} s",
                within.as_secs()
            ))),
        };
        if answered.is_err() {
            self.vault.forget(&request);
        }
        answered
    }

    /// Run a node's end of a transcript transfer: every `session` frame of `session`'s first. The inbox is taken
    /// before the first frame leaves, so no answer of the node's can arrive before anyone listens for it; it ends when
    /// the node's connection does, so a transfer never waits on a node that went away.
    /// Refused while an earlier transfer of the same session is still running: a second one would take the frames
    /// the first waits on, and both would drive the same session's move at once.
    pub fn transfer_inbox(
        &self,
        session: &str,
        node: &NodeId,
    ) -> Result<UnboundedReceiver<SessionBody>, Error> {
        let mut transfers = crate::locks::lock(&self.transfers);
        if transfers.contains_key(session) {
            return Err(Error::refused(format!(
                "{session} is already moving: a transfer of its transcript is under way"
            )));
        }
        let (tx, rx) = unbounded_channel();
        transfers.insert(session.to_owned(), (node.clone(), tx));
        Ok(rx)
    }

    /// The move of `session` is over, however it ended: the guard that says so is [`Moving`], dropped by its caller.
    fn end_move(&self, session: &str) {
        crate::locks::lock(&self.moves).remove(session);
    }

    /// Claim the move of `session`: refused while one is under way, since a second would stop a session the first is
    /// carrying and then start it again somewhere else. The claim is dropped when the returned guard is, so every
    /// failing path of a move gives it back.
    pub fn begin_move(&self, session: &str) -> Result<Moving<'_>, Error> {
        let mut moves = crate::locks::lock(&self.moves);
        if !moves.insert(session.to_owned()) {
            return Err(Error::refused(format!(
                "{session} is already moving: one move of a session runs at a time"
            )));
        }
        Ok(Moving {
            links: self,
            session: session.to_owned(),
        })
    }

    /// `session`'s transfer is over: its inbox is dropped, so a late frame of the node's is logged and dropped.
    pub fn transfer_done(&self, session: &str) {
        crate::locks::lock(&self.transfers).remove(session);
    }

    /// The node's connection ended: every transfer waiting on it is closed, so a move fails rather than hanging.
    fn transfer_ended(&self, node: &NodeId) {
        crate::locks::lock(&self.transfers).retain(|_, (of, _)| of != node);
    }

    /// Run one node's connection `wire` to its end: the sealed handshake (or a legacy node's unsealed one), then every
    /// frame. `db` checks the node's answer. Closed at once while [`HANDSHAKES_MAX`] others wait in their challenge.
    pub async fn serve(self: &Arc<Self>, db: &Mutex<Db>, mut wire: Wire) {
        let Ok(waiting) = self.handshakes.try_acquire() else {
            tracing::warn!(
                "node uplink: {HANDSHAKES_MAX} connections wait in their challenge already: one more closed"
            );
            return;
        };
        let Ok(bytes) = crate::digest::random_bytes(32) else {
            return;
        };
        let Ok(ephemeral) = Ephemeral::generate() else {
            return;
        };
        let offer = ChallengeOffer {
            v: MAJOR,
            challenge: Challenge(URL_SAFE_NO_PAD.encode(bytes)),
            ephemeral: Some(ephemeral.public().clone()),
            central_key: Some(self.central_key().clone()),
        };
        if !wire.send(serde_json::to_string(&offer).unwrap_or_default()) {
            return;
        }
        let text = tokio::select! {
            text = wire.rx.recv() => text,
            () = self.clock.sleep(ANSWER_WITHIN) => None,
        };
        let Some(text) = text else { return };
        let Some(Checked {
            node,
            name,
            sealed: handshake,
        }) = self.check(db, &offer, &text, &wire)
        else {
            return;
        };
        let is_sealed = handshake.is_some();
        if let Some(handshake) = handshake {
            let keys = match ephemeral.agree(&handshake.node_ephemeral, &handshake, Side::Central) {
                Ok(keys) => keys,
                Err(e) => {
                    let frame = Frame::new(
                        self.new_frame_id(),
                        1,
                        node,
                        Body::Error(refusal(ErrorCode::Malformed, None, e.message())),
                    );
                    wire.send(serde_json::to_string(&frame).unwrap_or_default());
                    return;
                }
            };
            let accept = self.central_key.accept(&handshake);
            if !wire.send(serde_json::to_string(&accept).unwrap_or_default()) {
                return;
            }
            wire = sealed(wire, keys);
            #[cfg(test)]
            if let Some(into) = self.recorded.get() {
                wire = super::wire::recorded(wire, Arc::clone(into));
            }
        } else {
            tracing::warn!(
                "node {name} ({}) answered with the legacy unsealed handshake of an earlier release: linked unsealed, its channel bound to no key, until it upgrades",
                node.0
            );
        }
        drop(waiting);
        let generation = self.next_generation();
        let closed = Arc::new(Notify::new());
        let others: Vec<NodeId> = self
            .nodes()
            .iter()
            .filter(|(id, link)| **id != node && link.name == name)
            .map(|(id, _)| id.clone())
            .collect();
        for other in &others {
            // The registry gave this node the name: a node that held it before was revoked.
            self.unlink(other);
        }
        {
            let mut nodes = self.nodes();
            let link = nodes.entry(node.clone()).or_insert_with(|| {
                let saved = crate::locks::lock(&self.restored)
                    .remove(&node)
                    .unwrap_or(0);
                NodeLink {
                    taken: Taken {
                        through: saved,
                        ahead: BTreeSet::new(),
                        saved,
                    },
                    ..NodeLink::default()
                }
            });
            link.name.clone_from(&name);
            let replaced = link.conn.replace(Conn {
                tx: wire.tx.clone(),
                generation,
                closed: Arc::clone(&closed),
                sealed: is_sealed,
                owner_review: false,
            });
            if let Some(replaced) = replaced {
                replaced.closed.notify_one();
            }
            link.waiting.clear();
            // Ahead entries are connection-local: a reconnect can send its hello ahead of unacknowledged frames,
            // or reuse sequence numbers from the last ack after a node restart.
            link.taken.ahead.clear();
            let through = link.taken.through;
            self.send_on(link, &node, Body::Ack(AckBody { through }));
        }
        tracing::info!("node {name} ({}) linked", node.0);
        let mut check = self.clock.sleep(LIVE_CHECK);
        let mut gap: Option<ReceiptGap<'_>> = None;
        loop {
            tokio::select! {
                biased;
                () = closed.notified() => break,
                () = async {
                    match &mut gap {
                        Some(gap) => gap.retry.as_mut().await,
                        None => pending().await,
                    }
                } => {
                    if wire.rx.is_closed() && wire.rx.is_empty() {
                        break;
                    }
                    if let Some(gap) = gap.take() {
                        self.retry_review(&node, generation, gap);
                    }
                }
                () = &mut check => {
                    let db = crate::locks::lock(db);
                    let live = registry::is_live(&db, &node);
                    drop(db);
                    if matches!(live, Ok(false)) {
                        self.unlink(&node);
                        break;
                    }
                    check = self.clock.sleep(LIVE_CHECK);
                }
                text = wire.rx.recv() => {
                    let Some(text) = text else { break };
                    match self.handle_message(&node, generation, &text, &mut gap) {
                        Next::Go => {}
                        Next::Close => break,
                    }
                }
            }
        }
        drop(gap);
        let mut nodes = self.nodes();
        if let Some(link) = nodes.get_mut(&node)
            && link
                .conn
                .as_ref()
                .is_some_and(|c| c.generation == generation)
        {
            link.conn = None;
            link.waiting.clear();
            tracing::info!("node {name} ({}) unlinked", node.0);
        }
        self.transfer_ended(&node);
    }

    /// The node `text` answers `offer` as, with its name, when its signature is one of its enrolled keys': over the
    /// sealed handshake's transcript when the answer carries its ephemeral key, else (a legacy node) over the
    /// challenge. Else the refusal sent on `wire` and `None`.
    fn check(
        &self,
        db: &Mutex<Db>,
        offer: &ChallengeOffer,
        text: &str,
        wire: &Wire,
    ) -> Option<Checked> {
        let refuse = |node: NodeId, error: ErrorBody| {
            let frame = Frame::new(self.new_frame_id(), 1, node, Body::Error(error));
            wire.send(serde_json::to_string(&frame).unwrap_or_default());
            None
        };
        if text.len() > ANSWER_MAX_BYTES {
            return refuse(
                NodeId(String::new()),
                refusal(
                    ErrorCode::Malformed,
                    None,
                    format!(
                        "a challenge answer of {} bytes: one is at most {ANSWER_MAX_BYTES}",
                        text.len()
                    ),
                ),
            );
        }
        let answer: ChallengeAnswer = match serde_json::from_str(text) {
            Ok(answer) => answer,
            Err(e) => {
                return refuse(
                    NodeId(String::new()),
                    refusal(
                        ErrorCode::Malformed,
                        None,
                        format!("not a challenge answer: {e}"),
                    ),
                );
            }
        };
        if !enroll::is_node_id(&answer.node.0) {
            return refuse(
                NodeId(String::new()),
                refusal(
                    ErrorCode::Unauthenticated,
                    None,
                    "not a node id the central issues (nd_ and 32 hexadecimal digits)",
                ),
            );
        }
        if answer.v != MAJOR {
            return refuse(
                answer.node,
                refusal(
                    ErrorCode::VersionUnsupported,
                    None,
                    format!("major {}; the central speaks {MAJOR}", answer.v),
                ),
            );
        }
        let handshake = match (&answer.ephemeral, &offer.ephemeral, &offer.central_key) {
            (Some(node_ephemeral), Some(central_ephemeral), Some(central_key)) => Some(Handshake {
                node: answer.node.clone(),
                challenge: offer.challenge.clone(),
                central_ephemeral: central_ephemeral.clone(),
                node_ephemeral: node_ephemeral.clone(),
                central_key: central_key.clone(),
            }),
            _ => None,
        };
        let signed = match &handshake {
            Some(handshake) => handshake.node_signed_bytes(),
            None => offer.challenge.signed_bytes(&answer.node),
        };
        let db = crate::locks::lock(db);
        let known = registry::verify_signed(&db, &answer.node, &signed, &answer.signature)
            .and_then(|verified| {
                Ok(if verified {
                    registry::node_name(&db, &answer.node)?
                } else {
                    None
                })
            });
        drop(db);
        match known {
            Ok(Some(name)) => Some(Checked {
                node: answer.node,
                name,
                sealed: handshake,
            }),
            // The node's key could not be read: not a refusal of the node, which the node would take as final.
            Err(e) => {
                tracing::warn!(
                    "node {}: its key could not be checked: {}",
                    answer.node.0,
                    e.message()
                );
                refuse(
                    answer.node,
                    refusal(
                        ErrorCode::NodeUnavailable,
                        None,
                        "the central could not read the node registry now: try again",
                    ),
                )
            }
            Ok(None) => {
                tracing::warn!(
                    "node {}: its answer to the challenge was refused",
                    answer.node.0
                );
                refuse(
                    answer.node,
                    refusal(
                        ErrorCode::Unauthenticated,
                        None,
                        "no key of an enrolled node signed this challenge: the node is unknown, revoked, or answered with another key",
                    ),
                )
            }
        }
    }

    /// One message of `node`'s connection `generation`.
    fn handle_message<'a>(
        &'a self,
        node: &NodeId,
        generation: u64,
        text: &str,
        gap: &mut Option<ReceiptGap<'a>>,
    ) -> Next {
        // Set by a frame that moved a fact the passes weigh; published once the nodes lock is released, below.
        let mut moved = false;
        let mut nodes = self.nodes();
        let Some(link) = nodes.get_mut(node) else {
            return Next::Close;
        };
        if link
            .conn
            .as_ref()
            .is_none_or(|c| c.generation != generation)
        {
            return Next::Close;
        }
        let frame = match decode(text) {
            Ok(frame) => frame,
            Err(refused) => {
                self.send_on(link, node, Body::Error(refused.to_body()));
                return Next::Go;
            }
        };
        if &frame.node != node {
            self.send_on(
                link,
                node,
                Body::Error(refusal(
                    ErrorCode::Unauthenticated,
                    Some(frame.id),
                    format!(
                        "this connection is node {}'s, not {}'s",
                        node.0, frame.node.0
                    ),
                )),
            );
            return Next::Go;
        }
        let held = gap.as_ref().map(|gap| &gap.reply);
        if link
            .ids
            .seq_of(&frame.id)
            .is_some_and(|seq| seq != frame.seq)
            || held.is_some_and(|held| (held.id == frame.id) != (held.seq == frame.seq))
        {
            self.send_on(
                link,
                node,
                Body::Error(refusal(
                    ErrorCode::Replay,
                    Some(frame.id),
                    format!(
                        "frame id or seq {} conflicts with an earlier frame",
                        frame.seq
                    ),
                )),
            );
            return Next::Go;
        }
        if held.is_some_and(|held| held.seq == frame.seq) {
            let through = link.taken.through;
            self.send_on(link, node, Body::Ack(AckBody { through }));
            return Next::Go;
        }
        let mut taken = link.taken.classify(frame.seq);
        if taken == Took::TooFarAhead
            && let Some(gap) = gap.take()
        {
            self.fail_review_ingestion(link, node, &gap.reply, "receive window exhausted", None);
            link.taken.consume(gap.reply.seq);
            link.ids.insert(gap.reply.id, gap.reply.seq);
            taken = link.taken.classify(frame.seq);
        }
        match taken {
            Took::New => {}
            Took::Again => {
                let through = link.taken.through;
                self.send_on(link, node, Body::Ack(AckBody { through }));
                return Next::Go;
            }
            Took::TooFarAhead => {
                let through = link.taken.through;
                self.send_on(
                    link,
                    node,
                    Body::Error(refusal(
                        ErrorCode::Malformed,
                        Some(frame.id),
                        format!(
                            "seq {}: {TAKEN_AHEAD_MAX} frames are held past {} already, which never came; send in seq order",
                            frame.seq,
                            through + 1
                        ),
                    )),
                );
                return Next::Close;
            }
        }
        if let Body::OwnerReview(body) = frame.body {
            self.receive_review(
                node,
                link,
                ReviewReply {
                    id: frame.id,
                    seq: frame.seq,
                    body,
                },
                text.len(),
                gap,
            );
            return Next::Go;
        }
        link.taken.consume(frame.seq);
        link.ids.insert(frame.id.clone(), frame.seq);
        let mut next = Next::Go;
        match frame.body {
            Body::Hello(hello) => {
                if hello.majors.contains(&MAJOR) {
                    let behind = hello.caps.self_upgrade >= 1
                        && hello.version.as_deref() != Some(self.release.as_str());
                    if hello.version != link.hello.as_ref().and_then(|h| h.version.clone()) {
                        link.told_failure = None;
                        tracing::info!(
                            "node {} runs {}; the central {}",
                            link.name,
                            hello
                                .version
                                .as_deref()
                                .unwrap_or("a release older than the self-upgrade"),
                            self.release
                        );
                    }
                    link.hello = Some(hello);
                    // The central's release, once per connection: a node that failed to move to it tries again here.
                    if behind {
                        let version = self.release.clone();
                        self.send_on(link, node, Body::Upgrade(UpgradeBody { version }));
                    }
                    // A node that links again may have restarted and lost every tail.
                    let files = self.placed.files_on(node);
                    self.ask_tails(link, node, files, Why::Linked);
                    // And every proxy on its mesh: its next `peers` goes whatever it was sent before.
                    if let Some(relay) = self.mesh_relay.get() {
                        relay.relinked(node);
                    }
                } else {
                    self.send_on(
                        link,
                        node,
                        Body::Error(refusal(
                            ErrorCode::VersionUnsupported,
                            Some(frame.id),
                            format!(
                                "the node speaks {:?}; the central speaks {MAJOR}",
                                hello.majors
                            ),
                        )),
                    );
                    next = Next::Close;
                }
            }
            Body::Load(load) => {
                if let Some(conn) = link.conn.as_mut() {
                    conn.owner_review = load
                        .capabilities
                        .iter()
                        .any(|c| c == CAPABILITY_OWNER_REVIEW);
                }
                self.vault.loaded(node, &link.name, &load.windows);
                if let Some(failed) = load
                    .upgrade
                    .as_ref()
                    .filter(|u| u.state == NodeUpgradeState::Failed)
                {
                    let key = (failed.version.clone(), failed.detail.clone());
                    if link.told_failure.as_ref() != Some(&key) {
                        tracing::warn!(
                            "node {}: its move to {} failed: {}",
                            link.name,
                            failed.version,
                            failed.detail.as_deref().unwrap_or("no detail")
                        );
                        link.told_failure = Some(key);
                        crate::locks::lock(&self.upgrade_failures).push(UpgradeFailure {
                            name: link.name.clone(),
                            running: link.hello.as_ref().and_then(|h| h.version.clone()),
                            upgrade: failed.clone(),
                        });
                    }
                }
                link.load = Some((load, self.clock.now()));
                // The node is alive and says so: a wait on `node:<name>`, an approval TTL and the offline sweep all
                // weigh that, so they run now instead of at the round's own wait. Published below, under no lock.
                moved = true;
            }
            Body::Ack(AckBody { through }) => {
                if through <= link.sent {
                    while link
                        .waiting
                        .first_key_value()
                        .is_some_and(|(&seq, _)| seq <= through)
                        && let Some((_, waiter)) = link.waiting.pop_first()
                    {
                        let outcome = match waiter.stop {
                            Some(stop) => self.placed.acknowledge_stop(
                                &stop.session,
                                stop.claim,
                                stop.attempt,
                            ),
                            None => Ok(()),
                        };
                        let _ = waiter.answer.send(outcome);
                    }
                }
            }
            Body::Error(error) => {
                if let Some(of) = &error.of {
                    match error.code {
                        ErrorCode::ApprovalMismatch => self.approvals.refused(node, of),
                        ErrorCode::PromptCancelled => self.approvals.cancelled(node, of),
                        ErrorCode::OpFailed => {
                            self.approvals.run_refused(node, of);
                        }
                        _ => {}
                    }
                }
                tracing::warn!(
                    "node {}: refused the central's frame {}: {}: {}",
                    link.name,
                    error.of.as_ref().map_or("", |id| id.0.as_str()),
                    error.code.as_str(),
                    error.detail
                );
                let refused = link
                    .waiting
                    .iter()
                    .find(|(_, waiter)| Some(&waiter.id) == error.of.as_ref())
                    .map(|(seq, _)| *seq);
                if let Some(waiter) = refused.and_then(|seq| link.waiting.remove(&seq)) {
                    let _ = waiter.answer.send(Err(Error::refused(format!(
                        "node {} refused the {}: {}: {}",
                        node.0,
                        waiter.frame_type,
                        error.code.as_str(),
                        error.detail
                    ))));
                }
                if error.code == ErrorCode::NodeUnavailable
                    && link.conn.as_ref().is_some_and(|c| c.sealed)
                    && let Some(of) = &error.of
                    && let Some(owner) = link.owner_reviews.iter().find_map(|(owner, pending)| {
                        (&pending.start_frame == of && pending.started.is_some())
                            .then(|| owner.clone())
                    })
                    && let Some(started) = link.owner_reviews.remove(&owner).and_then(|p| p.started)
                {
                    // This control refusal names a Start the node rejected before native dispatch.
                    // Keep the durable admission: a previous receipt must not resurface.
                    let _ = started.send(Err(Error::refused(error.detail)));
                }
            }
            Body::OwnerReview(_) => {} // Handled above.
            Body::Event(event) => match self.placed.event(node, &link.name, event) {
                EventTaken::Nothing => {}
                EventTaken::File { session, file } => {
                    self.ask_tails(link, node, vec![(session, file)], Why::Status);
                }
                EventTaken::Transcript {
                    session,
                    file,
                    offset,
                    data,
                } => match self.mirrors.write(node, &session, &file, offset, &data) {
                    Ok(None) => {}
                    Ok(Some(tail)) => {
                        self.send_on(link, node, Body::Tail(tail));
                    }
                    Err(e) => tracing::warn!(
                        "node {}: a transcript piece of {session} is dropped: {}",
                        link.name,
                        e.message()
                    ),
                },
            },
            Body::Approval(approval) => {
                let placed_here = self
                    .placed
                    .get(&approval.session)
                    .is_some_and(|placed| placed.node == *node);
                let request = approval.request.clone();
                let taken = if placed_here {
                    self.approvals
                        .requested(node, &link.name, approval, self.clock.now())
                } else {
                    Err(format!(
                        "{} is not a session the central placed on this node",
                        approval.session
                    ))
                };
                if let Err(why) = taken {
                    tracing::warn!(
                        "node {}: its approval request {request} is dropped: {why}",
                        link.name
                    );
                }
            }
            Body::ExecResult(result) => {
                let request = result.request.clone();
                if let Err(why) = self.execs.answered(node, result) {
                    tracing::warn!(
                        "node {}: its exec_result {request} is dropped: {why}",
                        link.name
                    );
                }
            }
            Body::HostExecResult(result) => {
                // Never logged whole: it carries the command's output.
                let request = result.request.clone();
                if let Err(why) = self.host_execs.answered(node, result) {
                    tracing::warn!(
                        "node {}: its host_exec_result {request} is dropped: {why}",
                        link.name
                    );
                }
            }
            Body::ExecModeResult(result) => {
                if let Some((load, _)) = link.load.as_mut() {
                    load.exec_mode = Some(result.mode);
                }
                let request = result.request.clone();
                if let Err(why) = self.exec_modes.answered(node, result) {
                    tracing::warn!(
                        "node {}: its exec_mode_result {request} is dropped: {why}",
                        link.name
                    );
                }
            }
            Body::Session(session) => {
                let name = session.session.clone();
                let sent = crate::locks::lock(&self.transfers)
                    .get(&name)
                    .is_some_and(|(of, inbox)| of == node && inbox.send(session).is_ok());
                if !sent {
                    tracing::warn!(
                        "node {}: a `session` frame of {name} arrived with no transfer waiting for it: dropped",
                        link.name,
                    );
                }
            }
            Body::VaultResult(result) => {
                // Never logged whole: a `resolved` answer carries values.
                let request = result.request.clone().unwrap_or_default();
                let capabilities = link
                    .load
                    .as_ref()
                    .map_or(&[][..], |(load, _)| load.capabilities.as_slice());
                if let Err(why) = self.vault.answered(node, &link.name, capabilities, result) {
                    tracing::warn!(
                        "node {}: its vault_result {request} is dropped: {why}",
                        link.name
                    );
                }
            }
            Body::Irc(irc) => {
                if let Some(relay) = self.mesh_relay.get() {
                    relay.from_node(node.clone(), irc);
                } else {
                    let result =
                        crate::mesh_bridge::failed(&irc.request, "the central bridges no mesh");
                    self.send_on(link, node, Body::IrcResult(result));
                }
            }
            Body::IrcResult(result) => {
                if let Some(relay) = self.mesh_relay.get() {
                    relay.answered(node, result);
                }
            }
            Body::Artifact(_) | Body::Ask(_) => {
                tracing::info!(
                    "node {}: its {} frame is not one this central handles yet",
                    link.name,
                    frame.body.frame_type().as_str()
                );
            }
            Body::Spawn(_)
            | Body::Send(_)
            | Body::Stop(_)
            | Body::Tail(_)
            | Body::Peers(_)
            | Body::Op(_)
            | Body::AskApproval(_)
            | Body::Exec(_)
            | Body::ExecMode(_)
            | Body::Upgrade(_)
            | Body::Vault(_)
            | Body::HostExec(_)
            | Body::Approve(_)
            | Body::Deny(_) => {
                let t = frame.body.frame_type().as_str();
                self.send_on(
                    link,
                    node,
                    Body::Error(refusal(
                        ErrorCode::Malformed,
                        Some(frame.id),
                        format!(
                            "the central does not take {t} frames: they go from central to node"
                        ),
                    )),
                );
            }
        }
        let through = link.taken.through;
        self.send_on(link, node, Body::Ack(AckBody { through }));
        // The nodes lock is released before the db's: every other path takes them in that order (`serve` drops the db
        // guard before `unlink`).
        drop(nodes);
        if moved {
            use crate::daemon::events::{DaemonEvent, publish};
            publish(&crate::locks::lock(&self.db), DaemonEvent::NodeMoved);
        }
        next
    }
}

/// The `through` saved for each node: the highest `seq` up to which the central took every frame of it.
fn frames_taken(db: &Db) -> Result<BTreeMap<NodeId, u64>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT node, taken_through FROM node_frames")?;
    let rows = stmt
        .query_map([], |r| Ok((NodeId(r.get(0)?), r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|(node, through)| (node, u64::try_from(through).unwrap_or(0)))
        .collect())
}

/// The provider `call` acts on: its own, or for a `read` the one every ref names, refused otherwise.
fn vault_provider(name: &str, call: &VaultCall) -> Result<Provider, Error> {
    match call {
        VaultCall::Unlock { provider, .. }
        | VaultCall::Lock { provider, .. }
        | VaultCall::Find { provider, .. }
        | VaultCall::Create { provider, .. } => Ok(*provider),
        VaultCall::Grant { .. }
        | VaultCall::Search { .. }
        | VaultCall::Resolve { .. }
        | VaultCall::Revoke { .. } => Err(Error::internal(format!(
            "a grant call for node {name}: grants are gone, the central sends window calls only"
        ))),
        VaultCall::Read { refs, .. } => {
            let first = refs.first().and_then(|r| Provider::of_ref(r));
            match first {
                Some(p) if refs.iter().all(|r| Provider::of_ref(r) == Some(p)) => Ok(p),
                _ => Err(Error::refused(format!(
                    "a read on node {name} names refs of one provider, each op://… or bw://…"
                ))),
            }
        }
    }
}

#[cfg(test)]
mod tests;
