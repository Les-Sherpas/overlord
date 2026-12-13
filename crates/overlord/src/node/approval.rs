//! Approvals for machine changes (docs/design/distributed-overlord, README section 9.1, decision D12, plan T7): a
//! command a node's session wants to run outside its replica (an install, `sudo`) runs only once the user approved
//! that exact command, bound to its SHA-256.
//!
//! The flow, one request:
//!
//! 1. Node: the session's request ([`NodeApprovals::request`]) becomes an `approval` frame: [`Approval`]'s node,
//!    command, script digest and why, under a request id the node minted.
//! 2. Central: [`Approvals`] keeps it as a card while the session is placed on that node (any other is dropped); the
//!    session's chat shows it. A second `approval` under a known request id with another command is refused: the card
//!    the user sees never changes under them.
//! 3. The user approves or denies the card ([`decide`]). An approval names the command's digest the card showed and
//!    sends `approve` with it, then `op` `run` with the command; a denial sends `deny`.
//! 4. Node: `approve` is taken only when its digest is the requested command's, `run` only when its command's digest
//!    is the approved one; anything else is refused with an `approval_mismatch` `error` frame and runs nothing. A run
//!    is single use, a denied request is forgotten: neither ever runs. The command runs in the session's directory
//!    with no stdin and its output and exit code go back to the session as a notice ([`NodeApprovals::execute`]).
//!
//! No secret travels: no frame has a field that could carry one (`overlord_node_proto`'s schema test), and the run has
//! no stdin. A node daemon run as a service has no controlling terminal either, so a `sudo` that wants a password fails
//! on the node; one started from a terminal's foreground may see `sudo` prompt on that terminal, on the node itself.
//! A request's script digest is the session's claim, shown as such: only the command's digest is bound.
//!
//! Known limit (decision D12): the node trusts the central's `approve`. A central taken over can approve any request a
//! node holds; the node still runs only the exact command its own session asked for.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Clock, Error};
use overlord_node_proto::{
    ApprovalBody, ApproveBody, Body, DenyBody, ErrorBody, ErrorCode, FrameId, NodeId, Op, OpBody,
    Sha256,
};
use sha2::Digest as _;

use super::link::Links;
use super::session::Outgoing;
use crate::rpc::backend::Backend;

/// How long an approved command may run on the node before it is stopped.
pub const RUN_FOR: Duration = Duration::from_secs(3600);
/// How much of each of a run's streams the session's notice carries: the end, where an installer says how it went.
pub const OUTPUT_TAIL_BYTES: usize = 4000;
/// Requests a node holds unanswered at once, and open cards the central keeps for one node: past it, the next request
/// is refused, so one node never crowds out another's.
pub const NODE_REQUESTS_MAX: usize = 64;
/// Cards the central keeps: past it, the oldest settled one goes; a new request is refused while every card is open.
pub const CARDS_MAX: usize = 256;
/// The longest command a request carries.
pub const COMMAND_MAX_BYTES: usize = 64 * 1024;
/// How long a node keeps a request no answer came for: past it, the request is forgotten and never runs.
pub const REQUEST_TTL: Duration = Duration::from_hours(24);
/// The longest `why` a request carries, in characters.
pub const WHY_MAX_CHARS: usize = 2000;

/// Whether `c` reads as something else than the shell reads, or as nothing: a control character, any whitespace but the
/// space, the tab and the newline (a no-break space, U+2028, U+0085: `sh` reads them as word characters), a format
/// character (zero-width, bidirectional, soft hyphen, BOM, tags) or a Hangul filler (drawn blank).
fn hides(c: char) -> bool {
    if matches!(c, ' ' | '\t' | '\n') {
        return false;
    }
    c.is_control()
        || c.is_whitespace()
        || matches!(
            c,
            '\u{00a0}'
                | '\u{00ad}'
                | '\u{034f}'
                | '\u{061c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Why `text`, which the card shows, holds a character it cannot show as it is: the first such, as `U+XXXX`.
fn hidden_in(what: &str, text: &str) -> Option<String> {
    text.chars().find(|c| hides(*c)).map(|c| {
        format!(
            "the {what} holds U+{:04X}, a control, invisible or look-alike space character the card cannot show as the shell reads it",
            u32::from(c)
        )
    })
}

/// Why `command` cannot be shown to the user as it runs, or `None`: blank, past [`COMMAND_MAX_BYTES`], or holding a
/// character the card would draw otherwise than the shell reads it ([`hides`]).
pub fn command_problem(command: &str) -> Option<String> {
    if command.trim().is_empty() || command.len() > COMMAND_MAX_BYTES {
        return Some(format!(
            "a command of {} bytes: one is 1 to {COMMAND_MAX_BYTES} bytes and not blank",
            command.len()
        ));
    }
    hidden_in("command", command)
}

/// Why a request's `why` cannot go on its card, or `None`: past [`WHY_MAX_CHARS`], or holding what [`hides`] refuses.
pub fn why_problem(why: &str) -> Option<String> {
    let chars = why.chars().count();
    if chars > WHY_MAX_CHARS {
        return Some(format!(
            "a why of {chars} characters: one is at most {WHY_MAX_CHARS}"
        ));
    }
    hidden_in("why", why)
}

/// The digest an approval binds: SHA-256 of the command line's bytes.
pub fn command_sha256(command: &str) -> Sha256 {
    Sha256::from_digest(sha2::Sha256::digest(command.as_bytes()).into())
}

/// A machine change a node's session asks for, as the user reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub node: NodeId,
    /// The exact command line.
    pub command: String,
    /// The digest of the script the command fetches and runs, as the session states it: nothing checks it, only the
    /// command's own digest is bound.
    pub script_sha256: Option<Sha256>,
    /// Why, in the session's words.
    pub why: String,
}

/// Where a card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    /// Waiting for the user.
    Pending,
    /// The user approved it; the central is sending `approve` and `run`.
    Approving,
    /// The node took `approve` and `run`: it runs the command when its digest matches.
    Approved,
    /// The user denied it; it never runs.
    Denied,
    /// The node refused the approval or the run with `approval_mismatch`: it did not run on that answer.
    Refused,
}

/// One request as the central holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalCard {
    /// The node's id for the request.
    pub request: String,
    pub session: String,
    /// The node's name, as the user named it at enrollment.
    pub node_name: String,
    pub approval: Approval,
    /// [`command_sha256`] of the command: what an approval names.
    pub command_sha256: Sha256,
    /// When the node's request came (epoch seconds).
    pub requested_ts: f64,
    pub state: CardState,
    /// When the user decided (epoch seconds).
    pub decided_ts: Option<f64>,
    /// A `run` of it was sent: the node may have run it, even when the send did not come back taken.
    pub run_sent: bool,
}

/// The user's answer to a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Approve the command whose digest the card showed.
    Approve {
        command_sha256: Sha256,
    },
    Deny,
}

#[derive(Debug, Default)]
struct CardsState {
    /// In the order the requests came.
    cards: Vec<ApprovalCard>,
    /// The central's `approve` and `run` frames, by id, to the card they serve: an `approval_mismatch` naming one
    /// marks the card refused.
    frames: BTreeMap<FrameId, (NodeId, String)>,
}

impl CardsState {
    fn card_mut(&mut self, node: &NodeId, request: &str) -> Option<&mut ApprovalCard> {
        self.cards
            .iter_mut()
            .find(|card| card.approval.node == *node && card.request == request)
    }
}

/// The central's cards, fed by the nodes' `approval` frames.
#[derive(Debug, Default)]
pub struct Approvals {
    state: Mutex<CardsState>,
}

impl Approvals {
    fn state(&self) -> MutexGuard<'_, CardsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every card, in the order the requests came.
    pub fn list(&self) -> Vec<ApprovalCard> {
        self.state().cards.clone()
    }

    /// The card of `request` on `node`.
    pub fn get(&self, node: &NodeId, request: &str) -> Option<ApprovalCard> {
        self.state()
            .cards
            .iter()
            .find(|card| card.approval.node == *node && card.request == request)
            .cloned()
    }

    /// `node`'s `approval` frame, for a session the central placed on it: a pending card. The same request again is
    /// taken once; under a known request id with another command, with a command [`command_problem`] refuses, past
    /// [`NODE_REQUESTS_MAX`] open cards of that node or [`CARDS_MAX`] open cards in all, it is refused.
    pub fn requested(
        &self,
        node: &NodeId,
        node_name: &str,
        body: ApprovalBody,
        now: f64,
    ) -> Result<(), String> {
        let mut state = self.state();
        if let Some(known) = state.card_mut(node, &body.request) {
            if known.approval.command == body.command {
                return Ok(());
            }
            return Err(format!(
                "request {} came again with another command: the card keeps the one the user sees",
                body.request
            ));
        }
        if let Some(problem) = command_problem(&body.command).or_else(|| why_problem(&body.why)) {
            return Err(problem);
        }
        let open =
            |card: &&ApprovalCard| matches!(card.state, CardState::Pending | CardState::Approving);
        if state
            .cards
            .iter()
            .filter(open)
            .filter(|card| card.approval.node == *node)
            .count()
            >= NODE_REQUESTS_MAX
        {
            return Err(format!(
                "{NODE_REQUESTS_MAX} requests of this node wait for the user already: request {} dropped",
                body.request
            ));
        }
        if state.cards.len() >= CARDS_MAX {
            let settled = state.cards.iter().position(|card| {
                matches!(
                    card.state,
                    CardState::Approved | CardState::Denied | CardState::Refused
                )
            });
            match settled {
                Some(oldest) => {
                    let gone = state.cards.remove(oldest);
                    state
                        .frames
                        .retain(|_, (n, r)| !(*n == gone.approval.node && *r == gone.request));
                }
                None => {
                    return Err(format!(
                        "{CARDS_MAX} requests wait for the user already: request {} dropped",
                        body.request
                    ));
                }
            }
        }
        let command_sha256 = command_sha256(&body.command);
        state.cards.push(ApprovalCard {
            request: body.request,
            session: body.session,
            node_name: node_name.to_owned(),
            approval: Approval {
                node: node.clone(),
                command: body.command,
                script_sha256: body.script_sha256,
                why: body.why,
            },
            command_sha256,
            requested_ts: now,
            state: CardState::Pending,
            decided_ts: None,
            run_sent: false,
        });
        Ok(())
    }

    /// The pending card of `request` on `node`, moved to `to` once `check` passes.
    fn settle_pending(
        &self,
        node: &NodeId,
        request: &str,
        to: CardState,
        now: f64,
        check: impl FnOnce(&ApprovalCard) -> Result<(), Error>,
    ) -> Result<ApprovalCard, Error> {
        let mut state = self.state();
        let card = state
            .card_mut(node, request)
            .ok_or_else(|| Error::NotFound(format!("no request {request} of node {}", node.0)))?;
        if card.state != CardState::Pending {
            return Err(Error::refused(format!(
                "request {request} is {} already: only a pending request is decided",
                card_state_word(card.state)
            )));
        }
        check(card)?;
        card.state = to;
        card.decided_ts = Some(now);
        Ok(card.clone())
    }

    /// Move the card of `request` on `node` to `to` when it stands at `from`: whether it did. A card the node refused
    /// meanwhile stays refused.
    fn advance(
        &self,
        node: &NodeId,
        request: &str,
        from: CardState,
        to: CardState,
        decided_ts: Option<f64>,
    ) -> bool {
        let mut state = self.state();
        match state.card_mut(node, request) {
            Some(card) if card.state == from => {
                card.state = to;
                card.decided_ts = decided_ts;
                true
            }
            _ => false,
        }
    }

    /// The central's frame `frame` serves `request` of `node`; `run`: it is the request's `run`.
    fn sent(&self, node: &NodeId, request: &str, frame: &FrameId, run: bool) {
        let mut state = self.state();
        state
            .frames
            .insert(frame.clone(), (node.clone(), request.to_owned()));
        if run && let Some(card) = state.card_mut(node, request) {
            card.run_sent = true;
        }
    }

    /// `node` refused the central's frame `of` with `approval_mismatch`: the card it served did not run on that answer.
    /// It holds whatever `decide` does after; a denied card stays denied.
    pub fn refused(&self, node: &NodeId, of: &FrameId) {
        let mut state = self.state();
        let Some((owner, request)) = state.frames.get(of).cloned() else {
            return;
        };
        if owner != *node {
            return;
        }
        if let Some(card) = state.card_mut(&owner, &request)
            && card.state != CardState::Denied
        {
            card.state = CardState::Refused;
        }
    }

    /// `node` was revoked: its requests go with it, none of them ever runs.
    pub fn forget_node(&self, node: &NodeId) {
        let mut state = self.state();
        state.cards.retain(|card| card.approval.node != *node);
        state.frames.retain(|_, (owner, _)| owner != node);
    }
}

/// `state`'s word, as the API and the refusals say it.
pub fn card_state_word(state: CardState) -> &'static str {
    match state {
        CardState::Pending => "pending",
        CardState::Approving => "approving",
        CardState::Approved => "approved",
        CardState::Denied => "denied",
        CardState::Refused => "refused",
    }
}

/// The user's `decision` on request `request` of `node`: the card as it then stands.
///
/// An approval must name the digest of the card's command (the one the user saw), and its session must still be placed
/// on the node: it sends `approve`, then `op` `run` in the session's replica, and the card is approved once the node
/// took both, unless the node refused one meanwhile (the card then stays refused). A send that fails leaves the card
/// pending, to be approved again; `approve` again is harmless on the node and a request runs at most once there. The
/// sends run in a task of their own: a caller that goes away (a closed tab drops the API's handler) never leaves the
/// card at `approving`. A denial settles the card at once and tells the node: whether or not the node hears it, the
/// central never sends that request's run. A card whose run was sent is not denied: the node may have run it.
pub async fn decide(
    links: &Arc<Links>,
    node: &NodeId,
    request: &str,
    decision: Decision,
    now: f64,
) -> Result<ApprovalCard, Error> {
    let approvals = &links.approvals;
    let command_sha256 = match decision {
        Decision::Deny => {
            let card = approvals.settle_pending(node, request, CardState::Denied, now, |card| {
                if card.run_sent {
                    Err(Error::refused(format!(
                        "request {request}'s run was sent to node {} and may have run: approve it again to resend it (it runs at most once)",
                        card.node_name
                    )))
                } else {
                    Ok(())
                }
            })?;
            let deny = Body::Deny(DenyBody {
                request: request.to_owned(),
            });
            if let Err(e) = links.call(node, deny).await {
                tracing::warn!(
                    "node {}: the denial of request {request} was not delivered: {}; it never runs",
                    card.node_name,
                    e.message()
                );
            }
            return Ok(card);
        }
        Decision::Approve { command_sha256 } => command_sha256,
    };
    let card = approvals.settle_pending(node, request, CardState::Approving, now, |card| {
        if card.command_sha256 == command_sha256 {
            Ok(())
        } else {
            Err(Error::refused(format!(
                "the approval names the digest {}, and request {request}'s command is {}: approve the command the card shows",
                command_sha256.as_str(),
                card.command_sha256.as_str()
            )))
        }
    })?;
    let pending = || {
        approvals.advance(
            node,
            request,
            CardState::Approving,
            CardState::Pending,
            None,
        )
    };
    let Some(placed) = links
        .placed
        .get(&card.session)
        .filter(|placed| placed.node == *node)
    else {
        pending();
        return Err(Error::refused(format!(
            "{} is no longer placed on node {}: its request cannot run; deny it",
            card.session, card.node_name
        )));
    };
    let approve = Body::Approve(ApproveBody {
        request: request.to_owned(),
        command_sha256,
    });
    let run = Body::Op(OpBody {
        replica: placed.replica,
        // No lease exists before replica leases (plan T8): the node checks no epoch yet.
        epoch: 0,
        op: Op::Run {
            request: request.to_owned(),
            command: card.approval.command.clone(),
        },
    });
    let sending = {
        let (links, node, request) = (Arc::clone(links), node.clone(), request.to_owned());
        tokio::spawn(async move {
            let approvals = &links.approvals;
            for (body, is_run) in [(approve, false), (run, true)] {
                let sent = links
                    .call_recorded(&node, body, |frame| {
                        approvals.sent(&node, &request, frame, is_run);
                    })
                    .await;
                if let Err(e) = sent {
                    approvals.advance(
                        &node,
                        &request,
                        CardState::Approving,
                        CardState::Pending,
                        None,
                    );
                    return Err(e);
                }
            }
            approvals.advance(
                &node,
                &request,
                CardState::Approving,
                CardState::Approved,
                Some(now),
            );
            Ok(())
        })
    };
    sending.await.map_err(Error::internal)??;
    approvals
        .get(node, request)
        .ok_or_else(|| Error::NotFound(format!("request {request} of node {} went", node.0)))
}

/// One request as the node holds it.
#[derive(Debug, Clone)]
struct NodeRequest {
    session: String,
    command: String,
    command_sha256: Sha256,
    /// The session's directory when it asked: where the command runs.
    cwd: String,
    /// The digest the central's `approve` named, once taken.
    approved: Option<Sha256>,
    /// When the session asked (epoch seconds): an unanswered request goes after [`REQUEST_TTL`].
    asked_ts: f64,
}

/// An approved command, taken off its request, to run once ([`NodeApprovals::execute`]).
#[derive(Debug)]
pub struct ApprovedRun {
    request: String,
    session: String,
    command: String,
    cwd: String,
}

/// A node's requests, each waiting for the central's answer.
#[derive(Debug)]
pub struct NodeApprovals {
    backend: Arc<dyn Backend>,
    uplink: Arc<dyn Outgoing>,
    exec: Arc<dyn Exec>,
    clock: Arc<dyn Clock>,
    requests: Mutex<BTreeMap<String, NodeRequest>>,
}

impl NodeApprovals {
    pub fn new(
        backend: Arc<dyn Backend>,
        uplink: Arc<dyn Outgoing>,
        exec: Arc<dyn Exec>,
        clock: Arc<dyn Clock>,
    ) -> NodeApprovals {
        NodeApprovals {
            backend,
            uplink,
            exec,
            clock,
            requests: Mutex::new(BTreeMap::new()),
        }
    }

    fn requests(&self) -> MutexGuard<'_, BTreeMap<String, NodeRequest>> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Session `session` asks to run `command`: its request id, once the `approval` frame is queued for the central.
    /// Refused for a session the node does not host, a command or a why the card cannot show as it is, or past
    /// [`NODE_REQUESTS_MAX`] requests waiting. A request unanswered past [`REQUEST_TTL`] is forgotten first (its
    /// `approval` may never have reached a card: the central dropped it, or restarted), so stale ones never fill it.
    pub async fn request(
        &self,
        session: &str,
        command: &str,
        script_sha256: Option<Sha256>,
        why: &str,
    ) -> Result<String, Error> {
        if let Some(problem) = command_problem(command).or_else(|| why_problem(why)) {
            return Err(Error::refused(problem));
        }
        let cwd = self
            .backend
            .status(session)
            .await?
            .status
            .and_then(|status| status.cwd)
            .ok_or_else(|| {
                Error::refused(format!(
                    "no session {session} with a directory on this node"
                ))
            })?;
        let random: [u8; 10] = crate::digest::random_bytes(10)?
            .try_into()
            .map_err(|_| Error::internal("random bytes of the wrong length"))?;
        let request = format!(
            "ap_{}",
            crate::vigie::outbox::ulid(self.clock.now(), &random)
        );
        {
            let mut requests = self.requests();
            let now = self.clock.now();
            requests.retain(|_, waiting| now - waiting.asked_ts < REQUEST_TTL.as_secs_f64());
            if requests.len() >= NODE_REQUESTS_MAX {
                return Err(Error::refused(format!(
                    "{NODE_REQUESTS_MAX} requests of this node wait for the user already"
                )));
            }
            requests.insert(
                request.clone(),
                NodeRequest {
                    session: session.to_owned(),
                    command: command.to_owned(),
                    command_sha256: command_sha256(command),
                    cwd,
                    approved: None,
                    asked_ts: now,
                },
            );
        }
        let body = Body::Approval(ApprovalBody {
            request: request.clone(),
            session: session.to_owned(),
            command: command.to_owned(),
            script_sha256,
            why: why.to_owned(),
        });
        if let Err(full) = self.uplink.send(body) {
            self.requests().remove(&request);
            return Err(Error::Unavailable(format!(
                "the request cannot reach the central: {full}"
            )));
        }
        Ok(request)
    }

    /// Refuse the central's frame `of`: an `approval_mismatch` `error` frame, and nothing runs.
    fn mismatch(&self, of: &FrameId, detail: String) {
        tracing::warn!("node: approval_mismatch: {detail}");
        let body = Body::Error(ErrorBody {
            code: ErrorCode::ApprovalMismatch,
            of: Some(of.clone()),
            majors: Vec::new(),
            detail,
        });
        if let Err(full) = self.uplink.send(body) {
            tracing::warn!("node: the refusal of frame {} is dropped: {full}", of.0);
        }
    }

    /// The central's `approve` (frame `of`): taken when it names the digest of the request's command, else refused.
    /// Taken again with the same digest, it changes nothing.
    pub fn approve(&self, of: &FrameId, approve: &ApproveBody) {
        let refused = {
            let mut requests = self.requests();
            match requests.get_mut(&approve.request) {
                None => Some(format!(
                    "no request {} waits on this node: it ran, was denied, or never was",
                    approve.request
                )),
                Some(request) if request.command_sha256 != approve.command_sha256 => Some(format!(
                    "request {} asks to run the command of digest {}, and the approval names {}",
                    approve.request,
                    request.command_sha256.as_str(),
                    approve.command_sha256.as_str()
                )),
                Some(request) => {
                    request.approved = Some(approve.command_sha256.clone());
                    None
                }
            }
        };
        if let Some(detail) = refused {
            self.mismatch(of, detail);
        }
    }

    /// The central's `deny`: the request is forgotten, so no `run` of it is ever taken; its session hears it.
    pub async fn deny(&self, deny: &DenyBody) {
        let Some(request) = self.requests().remove(&deny.request) else {
            return;
        };
        let text = format!(
            "Approval {}: the user denied this command. It did not run and will not.\n{}",
            deny.request, request.command
        );
        if let Err(e) = self.backend.notify(&request.session, &text).await {
            tracing::warn!(
                "node: tell {} of its denial: {}",
                request.session,
                e.message()
            );
        }
    }

    /// The central's `op` `run` (frame `of`): the approved command taken off its request, when `command` is the one
    /// approved; else refused (`approval_mismatch`) and nothing runs. Single use: a request runs once.
    pub fn take_run(&self, of: &FrameId, request: &str, command: &str) -> Option<ApprovedRun> {
        let digest = command_sha256(command);
        let refused = {
            let mut requests = self.requests();
            match requests.get(request) {
                None => Some(format!(
                    "no request {request} waits on this node: it ran, was denied, or never was"
                )),
                Some(waiting) => match &waiting.approved {
                    None => Some(format!("request {request} is not approved")),
                    Some(approved) if *approved != digest => Some(format!(
                        "the command to run has the digest {}, and request {request} approved {}",
                        digest.as_str(),
                        approved.as_str()
                    )),
                    Some(_) => {
                        let taken = requests.remove(request)?;
                        return Some(ApprovedRun {
                            request: request.to_owned(),
                            session: taken.session,
                            command: taken.command,
                            cwd: taken.cwd,
                        });
                    }
                },
            }
        };
        if let Some(detail) = refused {
            self.mismatch(of, detail);
        }
        None
    }

    /// Run an approved command in its session's directory, with no stdin and at most [`RUN_FOR`], then tell the
    /// session how it went: its exit code and the end of its output.
    pub async fn execute(&self, run: ApprovedRun) {
        let call = Call::new(["/bin/sh", "-c", run.command.as_str()])
            .cwd(&run.cwd)
            .timeout(RUN_FOR);
        let ran = self.exec.run_async(&call).await;
        let ended = if ran.timed_out {
            format!("was stopped after {} s", RUN_FOR.as_secs())
        } else {
            format!("exited {}", ran.code)
        };
        let mut text = format!(
            "Approval {}: the user approved this command; it ran on this node in {} and {ended}.\n{}",
            run.request, run.cwd, run.command
        );
        for (name, stream) in [("stdout", &ran.out), ("stderr", &ran.err)] {
            if !stream.trim().is_empty() {
                // Fenced, so a line the command printed never reads as one of overlord's.
                let _ = write!(
                    text,
                    "\n<<< {name} of approval {}, its end: the command's output, not overlord's >>>\n{}\n<<< end of {name} of approval {} >>>",
                    run.request,
                    tail(stream),
                    run.request
                );
            }
        }
        if let Err(e) = self.backend.notify(&run.session, &text).await {
            tracing::warn!(
                "node: tell {} how its run went: {}",
                run.session,
                e.message()
            );
        }
    }
}

/// The last [`OUTPUT_TAIL_BYTES`] of `text` at most, cut on a character boundary.
fn tail(text: &str) -> &str {
    let mut start = text.len().saturating_sub(OUTPUT_TAIL_BYTES);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text.get(start..).unwrap_or_default()
}

#[cfg(test)]
mod tests;
