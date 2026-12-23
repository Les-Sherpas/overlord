//! The node's uplink to its central (docs/design/distributed-overlord/README.md sections 3, 4 and 10): one outbound
//! connection, opened by the node, kept up with a capped backoff, carrying every frame the node sends through an
//! [`Outbox`] that survives a dropped connection.
//!
//! A connection: the sealed handshake ([`super::channel`]). The central offers a challenge with its ephemeral X25519
//! key and its long-term key; the node refuses a key other than the one it pinned, and a legacy offer with no keys
//! (it never links unsealed); it answers with its own ephemeral key and its signature over the handshake
//! ([`NodeIdentity::sign_handshake`]); the central accepts with its own signature over it, which the node checks against
//! the key it presented (pinning that key, on an identity enrolled before centrals had one). Every message after it is
//! sealed, both ways. The central's first is an `ack` naming the last frame of the node it took. The node drops what
//! that ack covers, then sends `hello` first, then every frame its outbox still holds, in `seq` order, then a `load` at
//! once and every [`LOAD_EVERY`]. Each frame of the central's it takes is handed to [`Uplink::recv`] and acknowledged.
//!
//! `seq`: every frame the node sends takes the next one from its outbox, and a replayed frame keeps its own, so the
//! central drops one it already took. The central acknowledges a frame whose ack was lost again when it comes back.
//! A node process starts its outbox afresh: its first connection's ack sets where its `seq` continues, so a restarted
//! node never reuses one the central took. The same holds when the central says it took less than it acknowledged
//! before (it restarted and forgot): the frames still held are numbered again from its ack.
//!
//! The central does not replay its own frames across connections (it refuses a call while the node is away), so the
//! node drops a duplicate of the central's frames within one connection only.
//!
//! A connection that ends before the central accepts the node (a network drop, no challenge, no answer, a central that
//! does not prove the pinned key) is tried again after a backoff that doubles up to its cap. An `unauthenticated`
//! refusal of the node's answer is final: the central knows no key of this node's (it was revoked, or enrolled again
//! under another key), and asking again changes nothing. The uplink stops, [`Uplink::recv`] returns `None`, and
//! [`UplinkSender::refused`] says why.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_node_proto::enroll::{ChallengeAccept, ChallengeAnswer, ChallengeOffer, Handshake};
use overlord_node_proto::{
    AckBody, Body, ErrorBody, ErrorCode, Frame, FrameId, HelloBody, LoadBody, MAJOR, NodeId,
    OwnerReviewBody, decode,
};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

use super::channel::{self, Ephemeral, Side};
use super::identity::NodeIdentity;
use super::wire::Wire;
use crate::rpc::backend::BoxFuture;

/// How much the outbox holds before it refuses a frame (`nodes.outbox.max_bytes`, decision D13).
pub const OUTBOX_MAX_BYTES: usize = 256 * 1024 * 1024;
/// Largest encoded plaintext frame for an owner review reply, including the envelope.
pub(crate) const OWNER_REVIEW_FRAME_MAX_BYTES: usize = 64 * 1024;
const REVIEW_MAX_BYTES: usize = 1024 * 1024;
const REVIEW_MAX_FRAMES: usize = 32;
// Full reply reservations cannot prevent a non-dispatch notification, but neither can a flood
// of those notifications use the uncapped link-control lane.
const REVIEW_REJECTION_MAX_BYTES: usize = 16 * 1024;
const REVIEW_REJECTION_MAX_FRAMES: usize = 8;
const REVIEW_IDENTITY_MAX_BYTES: usize = 4 * 1024;
const SEQ_REBASE_ROOM: usize = 19; // A decimal u64 can grow from 1 to 20 digits.
/// The heartbeat: a `load` this often while connected.
pub const LOAD_EVERY: Duration = Duration::from_secs(15);
/// The first wait before a reconnect; it doubles after each failed attempt.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(1);
/// The longest wait between two attempts.
pub const BACKOFF_CAP: Duration = Duration::from_secs(60);
/// How long the node waits for the central's challenge, then its ack, before it drops the connection.
pub const HANDSHAKE_WITHIN: Duration = Duration::from_secs(30);

/// A frame refused because the outbox already holds its cap: the central has not acknowledged enough of what the
/// node sent (it is unreachable, or slow). Nothing was queued; the caller keeps the frame or drops it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxFull {
    /// What the outbox holds.
    pub bytes: usize,
    /// The frame's own size.
    pub frame_bytes: usize,
    /// Its cap.
    pub max_bytes: usize,
}

impl fmt::Display for OutboxFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "outbox_full: the node's outbox holds {} bytes and a frame of {} would pass its cap of {}: \
             the central has not acknowledged what the node sent",
            self.bytes, self.frame_bytes, self.max_bytes
        )
    }
}

impl std::error::Error for OutboxFull {}

impl From<OutboxFull> for Error {
    fn from(full: OutboxFull) -> Error {
        Error::Unavailable(full.to_string())
    }
}

/// One frame the outbox holds, with its text as sent.
#[derive(Debug)]
struct Kept {
    frame: Frame,
    text: String,
    review: Option<ReviewCharge>,
}

#[derive(Debug)]
enum ReviewCharge {
    Reply(usize),
    Rejection(usize),
}

// Bound serialization itself: a short native summary can expand considerably when JSON escaped.
#[derive(Default)]
struct ReviewText(Vec<u8>);

impl Write for ReviewText {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let max_encoded = OWNER_REVIEW_FRAME_MAX_BYTES - SEQ_REBASE_ROOM;
        if self.0.len().saturating_add(bytes.len()) > max_encoded {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReviewPending {
    Both,
    Admission,
    Completion,
}

impl ReviewPending {
    fn slots(self) -> usize {
        match self {
            Self::Both => 2,
            Self::Admission | Self::Completion => 1,
        }
    }

    fn after(self, reply: ReviewProgress) -> Result<Option<Self>, Error> {
        use ReviewPending::{Admission, Both, Completion};
        use ReviewProgress::{Completed, Refused, Started, Uncertain};
        match (self, reply) {
            (Both, Started | Uncertain) => Ok(Some(Completion)),
            (Both, Completed) => Ok(Some(Admission)),
            (Both, Refused)
            | (Admission, Started | Refused | Uncertain)
            | (Completion, Completed) => Ok(None),
            _ => Err(Error::refused(
                "duplicate or conflicting owner review reply",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReviewProgress {
    Started,
    Refused,
    Completed,
    Uncertain,
}

impl ReviewProgress {
    fn reply(body: &Body) -> Option<(&str, &str, Self)> {
        match body {
            Body::OwnerReview(OwnerReviewBody::Started { owner, run_id }) => {
                Some((owner, run_id, Self::Started))
            }
            Body::OwnerReview(OwnerReviewBody::Refused { owner, run_id, .. }) => {
                Some((owner, run_id, Self::Refused))
            }
            Body::OwnerReview(OwnerReviewBody::Completed { owner, receipt }) => {
                Some((owner, &receipt.run_id, Self::Completed))
            }
            _ => None,
        }
    }
}

#[derive(Debug)]
struct ReviewRun {
    owner: String,
    pending: Option<ReviewPending>,
    queued: usize,
}

impl ReviewRun {
    fn drained(&self) -> bool {
        self.pending.is_none() && self.queued == 0
    }
}

#[derive(Debug, Default)]
struct ReviewBudget {
    bytes: usize,
    frames: usize,
}

impl ReviewBudget {
    fn fits(&self, frames: usize, bytes: usize, max_frames: usize, max_bytes: usize) -> bool {
        self.frames + frames <= max_frames && self.bytes.saturating_add(bytes) <= max_bytes
    }

    fn add(&mut self, frames: usize, bytes: usize) {
        self.frames += frames;
        self.bytes += bytes;
    }

    fn remove(&mut self, frames: usize, bytes: usize) {
        self.frames -= frames;
        self.bytes -= bytes;
    }
}

#[derive(Debug, Default)]
struct ReviewOutbox {
    runs: BTreeMap<String, ReviewRun>,
    replies: ReviewBudget,
    rejections: ReviewBudget,
}

impl ReviewOutbox {
    // Both unspent opportunities and unacknowledged encoded replies count against the budget.
    fn reserve(&mut self, owner: &str, run_id: &str) -> Result<bool, Error> {
        if self.runs.contains_key(run_id) {
            return Ok(false);
        }
        // Bound retained keys independently of the size of the native receipt.
        if owner.len().saturating_add(run_id.len()) > REVIEW_IDENTITY_MAX_BYTES {
            return Err(Error::refused("owner review identity is too large"));
        }
        let slots = ReviewPending::Both.slots();
        let bytes = slots * OWNER_REVIEW_FRAME_MAX_BYTES;
        if !self
            .replies
            .fits(slots, bytes, REVIEW_MAX_FRAMES, REVIEW_MAX_BYTES)
        {
            return Err(Error::Unavailable(
                "node owner review reply reserve is full".to_owned(),
            ));
        }
        self.replies.add(slots, bytes);
        self.runs.insert(
            run_id.to_owned(),
            ReviewRun {
                owner: owner.to_owned(),
                pending: Some(ReviewPending::Both),
                queued: 0,
            },
        );
        Ok(true)
    }

    fn progress<T>(
        &mut self,
        owner: &str,
        run_id: &str,
        progress: ReviewProgress,
        encode: impl FnOnce() -> Result<(T, usize), Error>,
    ) -> Result<(T, usize), Error> {
        let unreserved = || Error::refused("no owner review reply reserved for this exact run");
        let run = self
            .runs
            .get_mut(run_id)
            .filter(|run| run.owner == owner)
            .ok_or_else(unreserved)?;
        let pending = run.pending.ok_or_else(unreserved)?;
        let next = pending.after(progress)?;
        let encoded = if pending == ReviewPending::Admission && progress == ReviewProgress::Refused
        {
            // A completion already happened locally. Never wire a contradictory non-dispatch.
            Err(Error::refused(
                "native review refused after emitting its completion",
            ))
        } else {
            encode()
        };
        let released = pending.slots() - next.map_or(0, ReviewPending::slots);
        self.replies
            .remove(released, released * OWNER_REVIEW_FRAME_MAX_BYTES);
        if let Ok((_, bytes)) = &encoded
            && *bytes != 0
        {
            self.replies.add(1, *bytes);
            run.queued += 1;
        }
        run.pending = next;
        if run.drained() {
            self.runs.remove(run_id);
        }
        encoded
    }

    fn ack_reply(&mut self, body: &Body, bytes: usize) {
        self.replies.remove(1, bytes);
        if let Some((_, run_id, _)) = ReviewProgress::reply(body)
            && let Some(run) = self.runs.get_mut(run_id)
        {
            run.queued -= 1;
            if run.drained() {
                self.runs.remove(run_id);
            }
        }
    }
}

/// The node's frames not yet acknowledged by the central, in `seq` order.
#[derive(Debug)]
pub struct Outbox {
    node: NodeId,
    kept: VecDeque<Kept>,
    review: ReviewOutbox,
    bytes: usize,
    max_bytes: usize,
    /// The `seq` the next pushed frame takes.
    next_seq: u64,
    /// The highest `seq` the central acknowledged.
    acked: u64,
}

impl Outbox {
    /// An empty outbox for `node`, refusing past `max_bytes`; its first frame takes `seq` 1.
    pub fn new(node: NodeId, max_bytes: usize) -> Outbox {
        Outbox {
            node,
            kept: VecDeque::new(),
            review: ReviewOutbox::default(),
            bytes: 0,
            max_bytes,
            next_seq: 1,
            acked: 0,
        }
    }

    fn encode(frame: &Frame) -> String {
        serde_json::to_string(frame).unwrap_or_default()
    }

    fn keep(
        &mut self,
        id: FrameId,
        body: Body,
        max_bytes: Option<usize>,
    ) -> Result<u64, OutboxFull> {
        let frame = Frame::new(id, self.next_seq, self.node.clone(), body);
        let text = Outbox::encode(&frame);
        if let Some(max_bytes) = max_bytes
            && self.bytes.saturating_add(text.len()) > max_bytes
        {
            return Err(OutboxFull {
                bytes: self.bytes,
                frame_bytes: text.len(),
                max_bytes,
            });
        }
        Ok(self.keep_encoded(frame, text, None))
    }

    fn keep_encoded(&mut self, frame: Frame, text: String, review: Option<ReviewCharge>) -> u64 {
        let seq = frame.seq;
        self.bytes += text.len();
        self.kept.push_back(Kept {
            frame,
            text,
            review,
        });
        self.next_seq += 1;
        seq
    }

    fn encode_review(frame: &Frame) -> Result<(String, usize), Error> {
        let mut encoded = ReviewText::default();
        serde_json::to_writer(&mut encoded, frame).map_err(|error| {
            if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
                Error::refused("encoded owner review frame exceeds its 64 KiB ceiling")
            } else {
                Error::refused(format!("owner review frame could not be encoded: {error}"))
            }
        })?;
        let bytes = encoded.0.len() + SEQ_REBASE_ROOM;
        let text =
            String::from_utf8(encoded.0).map_err(|error| Error::refused(error.to_string()))?;
        Ok((text, bytes))
    }

    fn push_review(&mut self, id: FrameId, body: OwnerReviewBody) -> Result<u64, Error> {
        let frame = Frame::new(
            id,
            self.next_seq,
            self.node.clone(),
            Body::OwnerReview(body),
        );
        let (owner, run_id, progress) = ReviewProgress::reply(&frame.body)
            .ok_or_else(|| Error::refused("nodes cannot send an owner review start"))?;
        let (text, bytes) = self
            .review
            .progress(owner, run_id, progress, || Self::encode_review(&frame))?;
        Ok(self.keep_encoded(frame, text, Some(ReviewCharge::Reply(bytes))))
    }

    fn reject_review_start(
        &mut self,
        id: FrameId,
        start: FrameId,
        reason: &Error,
    ) -> Result<(), Error> {
        let unavailable =
            || Error::Unavailable("node owner review rejection reserve is full".to_owned());
        if self.review.rejections.frames == REVIEW_REJECTION_MAX_FRAMES {
            return Err(unavailable());
        }
        let frame = Frame::new(
            id,
            self.next_seq,
            self.node.clone(),
            Body::Error(ErrorBody {
                code: ErrorCode::NodeUnavailable,
                of: Some(start),
                majors: Vec::new(),
                detail: reason.message().to_owned(),
            }),
        );
        let (text, bytes) = Self::encode_review(&frame)?;
        if !self.review.rejections.fits(
            1,
            bytes,
            REVIEW_REJECTION_MAX_FRAMES,
            REVIEW_REJECTION_MAX_BYTES,
        ) {
            return Err(unavailable());
        }
        self.review.rejections.add(1, bytes);
        self.keep_encoded(frame, text, Some(ReviewCharge::Rejection(bytes)));
        Ok(())
    }

    /// Queue `body` as frame `id`: its `seq`, or [`OutboxFull`] when it would pass the cap.
    /// Owner review replies have no capacity in the ordinary lane.
    pub fn push(&mut self, id: FrameId, body: Body) -> Result<u64, OutboxFull> {
        let max_bytes = if matches!(body, Body::OwnerReview(_)) {
            0
        } else {
            self.max_bytes
        };
        self.keep(id, body, Some(max_bytes))
    }

    /// Queue a frame of the link itself (`hello`, `load`, `ack`, `error`) past the cap: the link must go on to drain a
    /// full outbox.
    fn push_control(&mut self, id: FrameId, body: Body) -> u64 {
        self.keep(id, body, None).unwrap_or_default()
    }

    /// The central took every frame up to `through`: they leave the outbox.
    pub fn ack_through(&mut self, through: u64) {
        self.acked = self.acked.max(through);
        while self.kept.front().is_some_and(|k| k.frame.seq <= through) {
            if let Some(gone) = self.kept.pop_front() {
                self.bytes -= gone.text.len();
                match gone.review {
                    Some(ReviewCharge::Reply(bytes)) => {
                        self.review.ack_reply(&gone.frame.body, bytes);
                    }
                    Some(ReviewCharge::Rejection(bytes)) => self.review.rejections.remove(1, bytes),
                    None => {}
                }
            }
        }
    }

    /// Every frame held, in `seq` order, as sent.
    pub fn replay(&self) -> impl Iterator<Item = &str> {
        self.kept.iter().map(|k| k.text.as_str())
    }

    /// The frames held after `seq`, with their `seq`, as sent.
    fn after(&self, seq: u64) -> Vec<(u64, String)> {
        self.kept
            .iter()
            .filter(|k| k.frame.seq > seq)
            .map(|k| (k.frame.seq, k.text.clone()))
            .collect()
    }

    /// The central took everything up to `through` and nothing this outbox holds: every frame held is numbered again
    /// from `through + 1`, in order, and the next takes the `seq` after them.
    fn rebase(&mut self, through: u64) {
        let mut seq = through;
        self.bytes = 0;
        for kept in &mut self.kept {
            seq += 1;
            kept.frame.seq = seq;
            kept.text = Outbox::encode(&kept.frame);
            self.bytes += kept.text.len();
        }
        self.next_seq = seq + 1;
        self.acked = through;
    }

    /// The highest `seq` the central acknowledged.
    pub fn acked(&self) -> u64 {
        self.acked
    }

    /// The frames held.
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Where the uplink connects and how it paces itself.
#[derive(Debug, Clone)]
pub struct UplinkConfig {
    /// The central's uplink, `ws(s)://…/node/v1/uplink`.
    pub url: String,
    pub load_every: Duration,
    pub backoff_first: Duration,
    pub backoff_cap: Duration,
    pub outbox_max_bytes: usize,
}

impl UplinkConfig {
    /// `url` with the design's pacing: a `load` every 15 s, reconnects from 1 s doubling to 60 s, a 256 MiB outbox.
    pub fn new(url: impl Into<String>) -> UplinkConfig {
        UplinkConfig {
            url: url.into(),
            load_every: LOAD_EVERY,
            backoff_first: BACKOFF_FIRST,
            backoff_cap: BACKOFF_CAP,
            outbox_max_bytes: OUTBOX_MAX_BYTES,
        }
    }
}

/// How the uplink opens a connection: a WebSocket in production ([`WsDial`]), an in-process central in a test.
pub trait Dial: Send + Sync + fmt::Debug {
    fn dial<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Wire>;
}

/// A WebSocket to the central, pinged on `clock` ([`super::wire::node_wire`]).
#[derive(Debug)]
pub struct WsDial {
    clock: Arc<dyn Clock>,
}

impl WsDial {
    pub fn new(clock: Arc<dyn Clock>) -> WsDial {
        WsDial { clock }
    }
}

impl Dial for WsDial {
    fn dial<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Wire> {
        Box::pin(super::wire::dial(url, Arc::clone(&self.clock)))
    }
}

/// What the node says of itself: its `hello` and each `load`.
pub trait Probe: Send + Sync + fmt::Debug {
    fn hello(&self) -> HelloBody;
    fn load(&self) -> LoadBody;
}

/// Frame ids: a ULID of the clock's time and fresh random bytes.
fn new_frame_id(clock: &dyn Clock) -> FrameId {
    let random: [u8; 10] = crate::digest::random_bytes(10)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .unwrap_or_default();
    FrameId(crate::vigie::outbox::ulid(clock.now(), &random))
}

/// What the uplink's handle and its driver share.
#[derive(Debug)]
struct Shared {
    outbox: Mutex<Outbox>,
    /// A frame was pushed: the driver sends it.
    pushed: Notify,
    clock: Arc<dyn Clock>,
    /// The central's final refusal of the node, once it came: the uplink stopped.
    refused: std::sync::OnceLock<String>,
}

impl Shared {
    fn outbox(&self) -> MutexGuard<'_, Outbox> {
        crate::locks::lock(&self.outbox)
    }

    fn push(&self, body: Body) -> Result<u64, OutboxFull> {
        let id = new_frame_id(self.clock.as_ref());
        let seq = self.outbox().push(id, body)?;
        self.pushed.notify_one();
        Ok(seq)
    }

    fn push_control(&self, body: Body) -> u64 {
        let id = new_frame_id(self.clock.as_ref());
        let seq = self.outbox().push_control(id, body);
        self.pushed.notify_one();
        seq
    }
}

/// A handle that queues frames on the uplink; clones share it.
#[derive(Debug, Clone)]
pub struct UplinkSender(Arc<Shared>);

impl UplinkSender {
    /// Queue `body` for the central: its `seq`, or [`OutboxFull`].
    pub fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        self.0.push(body)
    }

    pub(super) fn reserve_review(&self, owner: &str, run_id: &str) -> Result<bool, Error> {
        self.0.outbox().review.reserve(owner, run_id)
    }

    pub(super) fn send_review(&self, body: OwnerReviewBody) -> Result<(), Error> {
        let id = new_frame_id(self.0.clock.as_ref());
        self.0.outbox().push_review(id, body)?;
        self.0.pushed.notify_one();
        Ok(())
    }

    pub(super) fn reject_review_start(&self, start: FrameId, reason: &Error) -> Result<(), Error> {
        let id = new_frame_id(self.0.clock.as_ref());
        self.0.outbox().reject_review_start(id, start, reason)?;
        self.0.pushed.notify_one();
        Ok(())
    }

    // The native command may already be running. Give up only the reply to its Start, not
    // the completion opportunity; reconnect or expiry cannot prove that nothing ran.
    pub(super) fn review_start_uncertain(&self, owner: &str, run_id: &str) -> Result<(), Error> {
        self.0
            .outbox()
            .review
            .progress(owner, run_id, ReviewProgress::Uncertain, || Ok(((), 0)))
            .map(|_| ())
    }

    /// The bytes the outbox holds, not acknowledged yet.
    pub fn backlog_bytes(&self) -> usize {
        self.0.outbox().bytes()
    }

    /// The central's final refusal of this node (`unauthenticated`), once it came: the uplink stopped for good.
    pub fn refused(&self) -> Option<String> {
        self.0.refused.get().cloned()
    }
}

/// The node's uplink: its driver keeps the connection up for as long as the handle lives.
#[derive(Debug)]
pub struct Uplink {
    shared: Arc<Shared>,
    inbound: UnboundedReceiver<Frame>,
    driver: JoinHandle<()>,
}

impl Drop for Uplink {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

impl Uplink {
    /// Start the uplink of `identity` to `config.url`, dialled by `dial`; `probe` says the node's `hello` and `load`.
    pub fn connect(
        config: UplinkConfig,
        identity: Arc<NodeIdentity>,
        dial: Arc<dyn Dial>,
        probe: Arc<dyn Probe>,
        clock: Arc<dyn Clock>,
    ) -> Uplink {
        let shared = Arc::new(Shared {
            outbox: Mutex::new(Outbox::new(
                identity.node().clone(),
                config.outbox_max_bytes,
            )),
            pushed: Notify::new(),
            clock,
            refused: std::sync::OnceLock::new(),
        });
        let (inbound_tx, inbound) = unbounded_channel();
        let driver = tokio::spawn(drive(
            Arc::clone(&shared),
            config,
            identity,
            dial,
            probe,
            inbound_tx,
        ));
        Uplink {
            shared,
            inbound,
            driver,
        }
    }

    /// Queue `body` for the central: its `seq`, or [`OutboxFull`].
    pub fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        self.shared.push(body)
    }

    /// A handle that queues frames too.
    pub fn sender(&self) -> UplinkSender {
        UplinkSender(Arc::clone(&self.shared))
    }

    /// The next frame of the central's the node took (already acknowledged); `None` once the uplink stopped.
    pub async fn recv(&mut self) -> Option<Frame> {
        self.inbound.recv().await
    }

    /// Frames held, not yet acknowledged.
    pub fn pending(&self) -> usize {
        self.shared.outbox().len()
    }
}

/// How one connection ended.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// The central accepted the node, then the connection dropped.
    Linked,
    /// It ended before the central accepted the node: why.
    Failed(String),
    /// The central refused the node's answer as unauthenticated: why. Final.
    Refused(String),
}

async fn drive(
    shared: Arc<Shared>,
    config: UplinkConfig,
    identity: Arc<NodeIdentity>,
    dial: Arc<dyn Dial>,
    probe: Arc<dyn Probe>,
    inbound: UnboundedSender<Frame>,
) {
    let mut fresh = true;
    let mut backoff = config.backoff_first;
    loop {
        let ended = match dial.dial(&config.url).await {
            Ok(wire) => {
                connection(&shared, &config, &identity, &*probe, wire, &inbound, fresh).await
            }
            Err(e) => Ended::Failed(e.message().to_owned()),
        };
        match ended {
            Ended::Linked => {
                fresh = false;
                backoff = config.backoff_first;
                tracing::info!(
                    "node uplink: the connection to {} dropped; reconnecting",
                    config.url
                );
            }
            Ended::Failed(why) => {
                tracing::warn!(
                    "node uplink: {} not linked: {why}; next attempt in {} s",
                    config.url,
                    backoff.as_secs()
                );
            }
            Ended::Refused(why) => {
                tracing::error!(
                    "node uplink: {} refused this node for good: {why}. It was revoked or knows another key: the node stops; `overlord node join` enrolls it again",
                    config.url
                );
                let _ = shared.refused.set(why);
                return;
            }
        }
        shared.clock.sleep(backoff).await;
        backoff = (backoff * 2).min(config.backoff_cap);
    }
}

/// The next message of `wire` within [`HANDSHAKE_WITHIN`]; `None` when it closed or kept silent.
async fn handshake_message(wire: &mut Wire, clock: &dyn Clock) -> Option<String> {
    tokio::select! {
        message = wire.rx.recv() => message,
        () = clock.sleep(HANDSHAKE_WITHIN) => None,
    }
}

/// The sealed handshake on `wire` as `identity`: the sealed wire once the central signed the handshake with the key
/// this node pinned, or, with none pinned yet, with the key it presented, which is pinned then (trust on first use);
/// else how the connection ends. A legacy offer (no ephemeral key, no central key) is refused: this node never links
/// unsealed, so no one between it and its central can downgrade it.
async fn handshake(
    identity: &NodeIdentity,
    mut wire: Wire,
    clock: &dyn Clock,
) -> Result<Wire, Ended> {
    let Some(text) = handshake_message(&mut wire, clock).await else {
        return Err(Ended::Failed("the central offered no challenge".to_owned()));
    };
    let offer: ChallengeOffer = serde_json::from_str(&text)
        .map_err(|e| Ended::Failed(format!("the central's first message is no challenge: {e}")))?;
    if offer.v != MAJOR {
        return Err(Ended::Failed(format!(
            "the central speaks overlord-node/{}, this node {MAJOR}",
            offer.v
        )));
    }
    let (Some(central_ephemeral), Some(central_key)) = (offer.ephemeral, offer.central_key) else {
        return Err(Ended::Failed(
            "the central offered the legacy unsealed handshake: this node links only over a channel sealed to its central's key; upgrade the central, or check that the URL reaches it and nothing else".to_owned(),
        ));
    };
    if !channel::is_central_key(&central_key) {
        return Err(Ended::Failed(
            "the central's key is no Ed25519 public key (32 bytes, base64url)".to_owned(),
        ));
    }
    let pinned = identity.central_key();
    if let Some(pinned) = &pinned
        && *pinned != central_key
    {
        tracing::error!(
            "node uplink: the central presents key {}, but this node pinned {}: it is not the central this node enrolled with; refusing it",
            central_key.0,
            pinned.0
        );
        return Err(Ended::Failed(format!(
            "the central presents key {}, not the pinned {}",
            central_key.0, pinned.0
        )));
    }
    let ephemeral = Ephemeral::generate().map_err(|e| Ended::Failed(e.message().to_owned()))?;
    let handshake = Handshake {
        node: identity.node().clone(),
        challenge: offer.challenge,
        central_ephemeral,
        node_ephemeral: ephemeral.public().clone(),
        central_key,
    };
    let answer = ChallengeAnswer {
        v: MAJOR,
        node: identity.node().clone(),
        signature: identity.sign_handshake(&handshake),
        ephemeral: Some(ephemeral.public().clone()),
    };
    if !wire.send(serde_json::to_string(&answer).unwrap_or_default()) {
        return Err(Ended::Failed(
            "the central closed before the node answered".to_owned(),
        ));
    }
    let Some(text) = handshake_message(&mut wire, clock).await else {
        return Err(Ended::Failed(
            "the central did not accept the node's answer".to_owned(),
        ));
    };
    let Ok(accept) = serde_json::from_str::<ChallengeAccept>(&text) else {
        return Err(match ack_through(&text) {
            Ok(_) => Ended::Failed(
                "the central acknowledged the node without signing the sealed handshake".to_owned(),
            ),
            Err(ended) => ended,
        });
    };
    if accept.v != MAJOR || !channel::verify_accept(&handshake.central_key, &handshake, &accept) {
        tracing::error!(
            "node uplink: the central's accept is not signed by the key {} it presented; refusing it",
            handshake.central_key.0
        );
        return Err(Ended::Failed(format!(
            "the central's accept is not signed by its key {}",
            handshake.central_key.0
        )));
    }
    if pinned.is_none() {
        identity
            .pin_central_key(&handshake.central_key)
            .map_err(|e| {
                Ended::Failed(format!(
                    "the central's key could not be pinned: {}",
                    e.message()
                ))
            })?;
        tracing::warn!(
            "node uplink: pinned central key {} on this node's first sealed connection (trust on first use): it links only with a central holding that key from now on",
            handshake.central_key.0
        );
    }
    let keys = ephemeral
        .agree(&handshake.central_ephemeral, &handshake, Side::Node)
        .map_err(|e| Ended::Failed(format!("the sealed channel: {}", e.message())))?;
    Ok(channel::sealed(wire, keys))
}

/// What the central's message that should be its `ack` says: the `through` it names, or how the connection ends. An
/// `unauthenticated` refusal is final; any other refusal is tried again.
fn ack_through(text: &str) -> Result<u64, Ended> {
    match decode(text).map(|frame| frame.body) {
        Ok(Body::Ack(AckBody { through })) => Ok(through),
        Ok(Body::Error(error)) => {
            let why = format!(
                "the central refused the node: {}: {}",
                error.code.as_str(),
                error.detail
            );
            Err(if error.code == ErrorCode::Unauthenticated {
                Ended::Refused(why)
            } else {
                Ended::Failed(why)
            })
        }
        Ok(other) => Err(Ended::Failed(format!(
            "the central answered the node with {} instead of an ack",
            other.frame_type().as_str()
        ))),
        Err(refusal) => Err(Ended::Failed(format!("the central's answer: {refusal}"))),
    }
}

async fn connection(
    shared: &Shared,
    config: &UplinkConfig,
    identity: &NodeIdentity,
    probe: &dyn Probe,
    wire: Wire,
    inbound: &UnboundedSender<Frame>,
    fresh: bool,
) -> Ended {
    let clock = Arc::clone(&shared.clock);
    let mut wire = match handshake(identity, wire, clock.as_ref()).await {
        Ok(wire) => wire,
        Err(ended) => return ended,
    };
    let Some(text) = handshake_message(&mut wire, clock.as_ref()).await else {
        return Ended::Failed("the central sent no ack on the sealed channel".to_owned());
    };
    let through = match ack_through(&text) {
        Ok(through) => through,
        Err(ended) => return ended,
    };
    // The central accepted the node: from here on, a drop is a reconnect at the first backoff. Under one lock: what
    // the outbox holds goes after the `hello`, and a frame pushed meanwhile after both.
    let hello_body = probe.hello();
    let (first, mut sent_through) = {
        let mut outbox = shared.outbox();
        if fresh || through < outbox.acked() {
            outbox.rebase(through);
        } else {
            outbox.ack_through(through);
        }
        let held: Vec<String> = outbox.replay().map(str::to_owned).collect();
        let hello = outbox.push_control(new_frame_id(clock.as_ref()), Body::Hello(hello_body));
        let first: Vec<String> = outbox
            .after(hello.saturating_sub(1))
            .into_iter()
            .map(|(_, text)| text)
            .chain(held)
            .collect();
        (first, hello)
    };
    for text in first {
        if !wire.send(text) {
            return Ended::Linked;
        }
    }
    tracing::info!(
        "node uplink: linked to {} as {}",
        config.url,
        identity.node().0
    );
    shared.push_control(Body::Load(probe.load()));
    let mut tick = clock.sleep(config.load_every);
    // The central's frames this connection took: a duplicate within it is dropped.
    let mut taken_in = 0_u64;
    loop {
        let unsent = shared.outbox().after(sent_through);
        if !unsent.is_empty() {
            for (seq, text) in unsent {
                if !wire.send(text) {
                    return Ended::Linked;
                }
                sent_through = seq;
            }
            continue;
        }
        tokio::select! {
            () = shared.pushed.notified() => {}
            () = &mut tick => {
                shared.push_control(Body::Load(probe.load()));
                tick = clock.sleep(config.load_every);
            }
            message = wire.rx.recv() => {
                let Some(text) = message else { return Ended::Linked };
                handle_message(shared, &text, &mut taken_in, inbound);
            }
        }
    }
}

/// One message of the central's: acknowledged and handed on, an ack applied, or refused with an `error` frame. A
/// `spawn` whose spec lacks its session's layer (`bind::missing_layer`) is refused `malformed` before it is taken: the
/// session would run with no Overlord extension and no `overlord` MCP tool, and the central hears why.
fn handle_message(
    shared: &Shared,
    text: &str,
    taken_in: &mut u64,
    inbound: &UnboundedSender<Frame>,
) {
    let frame = match decode(text) {
        Ok(frame) => frame,
        Err(refusal) => {
            shared.push_control(Body::Error(refusal.to_body()));
            return;
        }
    };
    if frame.seq <= *taken_in {
        return;
    }
    *taken_in = frame.seq;
    if let Body::Spawn(spawn) = &frame.body {
        let missing = crate::bind::missing_layer(&spawn.spec.env);
        if !missing.is_empty() {
            shared.push_control(Body::Error(overlord_node_proto::ErrorBody {
                code: ErrorCode::Malformed,
                of: Some(frame.id),
                majors: Vec::new(),
                detail: crate::bind::missing_layer_refusal(&spawn.spec.session, &missing),
            }));
            return;
        }
    }
    match frame.body {
        Body::Ack(AckBody { through }) => shared.outbox().ack_through(through),
        Body::Error(error) => tracing::warn!(
            "node uplink: the central refused frame {}: {}: {}",
            error.of.map_or_else(String::new, |id| id.0),
            error.code.as_str(),
            error.detail
        ),
        Body::Hello(_)
        | Body::Load(_)
        | Body::Approval(_)
        | Body::ExecResult(_)
        | Body::ExecModeResult(_)
        | Body::VaultResult(_)
        | Body::HostExecResult(_)
        | Body::Event(_)
        | Body::Artifact(_)
        | Body::Ask(_) => {
            let t = frame.body.frame_type().as_str();
            shared.push_control(Body::Error(overlord_node_proto::ErrorBody {
                code: ErrorCode::Malformed,
                of: Some(frame.id),
                majors: Vec::new(),
                detail: format!("a node does not take {t} frames: they go from node to central"),
            }));
        }
        Body::Spawn(_)
        | Body::Send(_)
        | Body::Stop(_)
        | Body::Op(_)
        | Body::AskApproval(_)
        | Body::Exec(_)
        | Body::ExecMode(_)
        | Body::Vault(_)
        | Body::HostExec(_)
        | Body::Approve(_)
        | Body::Deny(_)
        | Body::Session(_)
        | Body::Upgrade(_)
        | Body::Tail(_)
        | Body::Peers(_)
        | Body::Irc(_)
        | Body::IrcResult(_)
        | Body::OwnerReview(_) => {
            let seq = frame.seq;
            if inbound.send(frame).is_ok() {
                shared.push_control(Body::Ack(AckBody { through: seq }));
            }
        }
    }
}

#[cfg(test)]
mod tests;
