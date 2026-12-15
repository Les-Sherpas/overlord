//! Approvals for machine changes (docs/design/distributed-overlord, README section 9.1, decision D12): a
//! command a node's session wants to run outside its replica (an install, `sudo`) runs only once the user approved
//! that exact command, bound to its SHA-256.
//!
//! The flow, one request:
//!
//! 0. The session asks with its overlord MCP tool `node_ask_approval`, served by the central (a node session's MCP
//!    entry reaches the central): the central sends its node an `ask_approval` (`rpc::remote`), which the node makes
//!    its own request ([`NodeApprovals::ask`]); a refusal there is told to the session.
//! 1. Node: the session's request ([`NodeApprovals::request`]) becomes an `approval` frame: [`Approval`]'s node,
//!    command, script digest and why, under a request id the node minted.
//! 2. Central: [`Approvals`] keeps it as a card while the session is placed on that node (any other is dropped); the
//!    session's chat shows it. A second `approval` under a known request id with another command is refused: the card
//!    the user sees never changes under them.
//! 3. The user approves or denies the card ([`decide`]). An approval names the command's digest the card showed and
//!    sends `approve` with it, then `op` `run` with the command; a denial sends `deny`.
//! 4. Node: `approve` is taken only when its digest is the requested command's, `run` only when its command's digest
//!    is the approved one; anything else is refused with an `approval_mismatch` `error` frame and runs nothing. A run
//!    is single use, a denied request is forgotten: neither ever runs.
//! 5. Node: before anything spawns, the node draws its own confirm ([`super::local_approval`]): a dialog on the node's
//!    screen showing the full command, its directory, the session that asked and its why (quoted as the session's
//!    claim), then Touch ID or the Mac password ([`NodeApprovals::execute`]). Denied, cancelled or unanswered within
//!    [`LOCAL_CONFIRM_WITHIN`], nothing runs: the central gets a `prompt_cancelled` `error` frame naming the `run`, and
//!    the session a notice. A node with no confirm (not macOS, no helper) runs no machine change: `op_failed`. A node
//!    whose own `nodes.exec` is `unattended` (its user approved that on the node, [`super::node_exec`]) draws no
//!    confirm: the card's approval in the central's panel is the user's yes. Once approved there, the command runs in
//!    the session's directory with no stdin and its output and exit code go back to the session as a notice.
//! 6. A `sudo` in it asks for the password on the node itself, in the OS's own dialog ([`PasswordPrompt`]: `sudo`'s
//!    askpass, macOS's dialog through `osascript`); the user types it there. A cancelled prompt is answered to the
//!    central with a `prompt_cancelled` `error` frame naming the `run`, and its card says so.
//!
//! No secret travels: no frame has a field that could carry one (`overlord_node_proto`'s schema test), the run has no
//! stdin, and the password goes from the dialog to `sudo`'s pipe only. A node with no [`PasswordPrompt`] has no
//! confirm either, so it runs no machine change. A request's script digest is the session's claim, shown as such: only
//! the command's digest is bound.
//!
//! Known limits (decision D12, security finding NODE-5): the node no longer trusts the central's `approve` alone. A
//! central taken over can approve any request a node holds and send its `run`; the command still runs only once the
//! user approved it again on the node's own screen, which shows it whole ([`COMMAND_MAX_BYTES`] at most). The request
//! itself still comes from the central (`ask_approval`), so the session and why the node's confirm names are what the
//! central relayed: the confirm quotes them as the session's claim. A run's askpass lives in a private directory (0700)
//! of the node user: a process of that same user, the node's sessions included, could still reach it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::{
    ApprovalBody, ApproveBody, AskApprovalBody, Body, DenyBody, ErrorBody, ErrorCode, ExecMode,
    FrameId, NodeId, Op, OpBody, Sha256,
};
use sha2::Digest as _;

use super::lease::NO_LEASE;
use super::link::Links;
use super::local_approval::{Confirmed, LocalApprover, visible};
use super::session::Outgoing;
use crate::rpc::backend::Backend;

/// How long an approved command may run on the node before it is stopped: `nodes.approval-run-seconds`
/// (`overlordd.json`; the node daemon holds no workspace to read a stored one from).
pub(crate) fn run_for(env: &Env) -> Duration {
    duration(
        env,
        crate::config::daemon::APPROVAL_RUN,
        crate::config::daemon::APPROVAL_RUN_DEFAULT,
    )
}

/// How long a node keeps a request no answer came for: `nodes.approval-request-ttl-seconds`.
pub(crate) fn request_ttl(env: &Env) -> Duration {
    duration(
        env,
        crate::config::daemon::APPROVAL_REQUEST_TTL,
        crate::config::daemon::APPROVAL_REQUEST_TTL_DEFAULT,
    )
}

/// The two above as a `Duration`, read from the host's file.
fn duration(env: &Env, id: &str, default: i64) -> Duration {
    let seconds = crate::config::daemon::daemon_number(env, id, default).unwrap_or(default);
    #[allow(
        clippy::as_conversions,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds, refused below 1 when it is set"
    )]
    Duration::from_secs(seconds.max(1) as u64)
}

/// How much of each of a run's streams the session's notice carries: the end, where an installer says how it went.
pub const OUTPUT_TAIL_BYTES: usize = 4000;
/// Requests a node holds unanswered at once, and open cards the central keeps for one node: past it, the next request
/// is refused, so one node never crowds out another's.
pub const NODE_REQUESTS_MAX: usize = 64;
/// Cards the central keeps: past it, the oldest settled one goes; a new request is refused while every card is open.
pub const CARDS_MAX: usize = 256;
/// The longest command a request carries: what the node's confirm shows whole, short enough to read before approving.
pub const COMMAND_MAX_BYTES: usize = 16 * 1024;
/// How long the node's own confirm of an approved command waits for the user.
pub const LOCAL_CONFIRM_WITHIN: Duration = Duration::from_secs(300);
/// The node's confirm's title for a machine change.
const LOCAL_CONFIRM_TITLE: &str = "Overlord: run a machine change on this computer?";
/// The longest `why` a request carries, in characters.
pub const WHY_MAX_CHARS: usize = 2000;

/// Whether `c` reads as something else than the shell reads, or as nothing: a control character, any whitespace but the
/// space, the tab and the newline (a no-break space, U+2028, U+0085: `sh` reads them as word characters), a format
/// character (zero-width, bidirectional, soft hyphen, BOM, tags) or a Hangul filler (drawn blank).
pub(crate) fn hides(c: char) -> bool {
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
    /// The user denied, cancelled or left unanswered a prompt on the node (`prompt_cancelled`): its own confirm of the
    /// command, and nothing ran; or the password prompt of a `sudo` in it, and what needed the password did not run.
    Cancelled,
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
        crate::locks::lock(&self.state)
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
                    CardState::Approved
                        | CardState::Denied
                        | CardState::Refused
                        | CardState::Cancelled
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

    /// `node` answered the central's `run` frame `of` with `prompt_cancelled`: the user cancelled the command's password
    /// prompt on the node. A card the node refused or the user denied keeps that state.
    pub fn cancelled(&self, node: &NodeId, of: &FrameId) {
        let mut state = self.state();
        let Some((owner, request)) = state.frames.get(of).cloned() else {
            return;
        };
        if owner != *node {
            return;
        }
        if let Some(card) = state.card_mut(&owner, &request)
            && matches!(card.state, CardState::Approving | CardState::Approved)
        {
            card.state = CardState::Cancelled;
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
        CardState::Cancelled => "cancelled",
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
        // An approved run needs no lease: it carries none.
        epoch: NO_LEASE.0,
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
    /// The script digest the session states, shown on the node's confirm as its claim.
    script_sha256: Option<Sha256>,
    /// Why the session asks, shown on the node's confirm as its claim.
    why: String,
    /// The session's directory when it asked: where the command runs.
    cwd: String,
    /// The digest the central's `approve` named, once taken.
    approved: Option<Sha256>,
    /// When the session asked (epoch seconds): an unanswered request goes after the node's request TTL.
    asked_ts: f64,
}

/// How an approved command's `sudo` asks for the password on the node: the OS's own dialog, through `sudo`'s askpass.
///
/// Each run gets a private directory (0700) under `runs_dir`, removed once it ends, holding [`ASKPASS`] (the program
/// `SUDO_ASKPASS` names: macOS's dialog through `osascript`, the password printed to `sudo`'s pipe only), a `sudo` that
/// runs `/usr/bin/sudo -A` with it (first on the run's `PATH`), and the dialog's text. A `sudo` named by its full path
/// asks through the askpass only when given `-A`, as Homebrew's installer does whenever `SUDO_ASKPASS` is set. When
/// the user cancels the dialog, the askpass leaves the mark [`CANCELLED`] in the directory, and only then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordPrompt {
    /// Where each run's directory is made.
    pub runs_dir: PathBuf,
    /// The node's `PATH`, which the run gets after its own directory.
    pub path: String,
}

/// The askpass program in a run's directory.
pub const ASKPASS: &str = "askpass";
/// The mark the askpass leaves in a run's directory when the user cancels its dialog.
pub const CANCELLED: &str = "cancelled";
/// The most of a command the dialog shows, in characters.
const PROMPT_COMMAND_CHARS: usize = 300;

const ASKPASS_SCRIPT: &str = r#"#!/bin/sh
# sudo's askpass for one approved run: macOS's dialog, the password printed to sudo's pipe and nowhere else.
# A cancel leaves the mark `cancelled` beside this script; any other failure leaves none.
here=$(dirname "$0")
exec /usr/bin/osascript \
  -e 'on run argv' \
  -e 'try' \
  -e 'return text returned of (display dialog (item 1 of argv) default answer "" with hidden answer with title "Overlord" with icon caution buttons {"Cancel", "OK"} default button "OK" cancel button "Cancel")' \
  -e 'on error errText number errNum' \
  -e 'if errNum is -128 then do shell script ": > " & quoted form of (item 2 of argv)' \
  -e 'error errText number errNum' \
  -e 'end try' \
  -e 'end run' \
  "$(cat "$here/prompt")" "$here/cancelled"
"#;

const SUDO_SCRIPT: &str = "#!/bin/sh\nexec /usr/bin/sudo -A \"$@\"\n";

impl PasswordPrompt {
    /// The node's prompt: on macOS, its dialog, each run's directory under `runs_dir`; elsewhere none, as no OS dialog
    /// is sure to be there (a server has no screen).
    pub fn for_node(env: &Env, runs_dir: PathBuf) -> Option<PasswordPrompt> {
        cfg!(target_os = "macos").then(|| PasswordPrompt {
            runs_dir,
            path: env
                .get("PATH")
                .filter(|path| !path.is_empty())
                .unwrap_or("/usr/bin:/bin:/usr/sbin:/sbin")
                .to_owned(),
        })
    }

    /// `run`'s directory, with its askpass, its `sudo` and the dialog's text written.
    fn prepare(&self, run: &ApprovedRun) -> std::io::Result<PromptedRun> {
        std::fs::create_dir_all(&self.runs_dir)?;
        let dir = tempfile::Builder::new()
            .prefix("run-")
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir_in(&self.runs_dir)?;
        let mut shown: String = run.command.chars().take(PROMPT_COMMAND_CHARS).collect();
        if shown.len() < run.command.len() {
            shown.push('…');
        }
        let text = format!(
            "A command you approved in Overlord (request {}) asks for your password to run on this computer:\n\n{shown}",
            run.request
        );
        write_private(&dir.path().join("prompt"), text.as_bytes(), 0o600)?;
        write_private(&dir.path().join(ASKPASS), ASKPASS_SCRIPT.as_bytes(), 0o700)?;
        write_private(&dir.path().join("sudo"), SUDO_SCRIPT.as_bytes(), 0o700)?;
        Ok(PromptedRun { dir })
    }
}

/// Write `bytes` to a new file `path` readable by the node's user alone (`mode`).
fn write_private(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?
        .write_all(bytes)
}

/// One run's prompt directory ([`PasswordPrompt`]), removed when dropped.
#[derive(Debug)]
struct PromptedRun {
    dir: tempfile::TempDir,
}

impl PromptedRun {
    /// `call` asking through this directory's askpass: `SUDO_ASKPASS`, and its `sudo` first on `PATH`.
    fn apply(&self, call: Call, path: &str) -> std::io::Result<Call> {
        let dir = self.dir.path().to_str().ok_or_else(|| {
            std::io::Error::other(format!(
                "the run's directory {} is not UTF-8",
                self.dir.path().display()
            ))
        })?;
        Ok(call
            .env_add("SUDO_ASKPASS", format!("{dir}/{ASKPASS}"))
            .env_add("PATH", format!("{dir}:{path}")))
    }

    /// Whether the user cancelled the dialog: the askpass left its mark.
    fn cancelled(&self) -> bool {
        self.dir.path().join(CANCELLED).exists()
    }
}

/// An approved command, taken off its request, to run once ([`NodeApprovals::execute`]).
#[derive(Debug)]
pub struct ApprovedRun {
    /// The central's `run` frame: what a refusal of the run names.
    of: FrameId,
    request: String,
    session: String,
    command: String,
    cwd: String,
    script_sha256: Option<Sha256>,
    why: String,
}

impl ApprovedRun {
    /// What the node's confirm shows of this run, whole: the command, its directory, the session that asked, and the
    /// session's why and script digest quoted as its claim. Every character that could hide what runs is written as
    /// `<U+XXXX>` ([`visible`]).
    pub fn confirm_text(&self) -> String {
        let script = self
            .script_sha256
            .as_ref()
            .map_or("none stated", Sha256::as_str);
        format!(
            "Overlord's central approved this machine change and asks this computer to run it as you (request {}):\n\n\
             {}\n\nDirectory: {}\nAsked by session {}, which says why (the session's claim, not checked):\n\"{}\"\n\
             Script digest the session states (not checked): {script}\n\nApprove only a change you expect. Approve, \
             then Touch ID or your Mac password, runs it once; a sudo in it asks for your password again.",
            self.request,
            visible(&self.command),
            visible(&self.cwd),
            visible(&self.session),
            visible(&self.why)
        )
    }
}

/// A node's requests, each waiting for the central's answer.
#[derive(Debug)]
pub struct NodeApprovals {
    backend: Arc<dyn Backend>,
    uplink: Arc<dyn Outgoing>,
    exec: Arc<dyn Exec>,
    clock: Arc<dyn Clock>,
    /// How a `sudo` asks for the password; none: it gets no prompt.
    prompt: Option<PasswordPrompt>,
    /// The node's own confirm, drawn before an approved command runs.
    approver: Arc<LocalApprover>,
    /// `nodes.approval-run-seconds`, resolved once when the node daemon starts: a run past it is stopped.
    run_for: Duration,
    /// `nodes.approval-request-ttl-seconds`: a request unanswered past it is forgotten and never runs.
    request_ttl: Duration,
    requests: Mutex<BTreeMap<String, NodeRequest>>,
    /// The node daemon's environment: its `nodes.exec` is read at each run ([`NodeApprovals::confirmed`]).
    env: Env,
}

impl NodeApprovals {
    pub fn new(
        backend: Arc<dyn Backend>,
        uplink: Arc<dyn Outgoing>,
        exec: Arc<dyn Exec>,
        clock: Arc<dyn Clock>,
        prompt: Option<PasswordPrompt>,
        approver: Arc<LocalApprover>,
        env: &Env,
    ) -> NodeApprovals {
        NodeApprovals {
            backend,
            uplink,
            exec,
            clock,
            prompt,
            approver,
            run_for: run_for(env),
            request_ttl: request_ttl(env),
            requests: Mutex::new(BTreeMap::new()),
            env: env.clone(),
        }
    }

    fn requests(&self) -> MutexGuard<'_, BTreeMap<String, NodeRequest>> {
        crate::locks::lock(&self.requests)
    }

    /// Session `session` asks to run `command`: its request id, once the `approval` frame is queued for the central.
    /// Refused for a session the node does not host, a command or a why the card cannot show as it is, or past
    /// [`NODE_REQUESTS_MAX`] requests waiting. A request unanswered past `nodes.approval-request-ttl-seconds` is
    /// forgotten first (its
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
            requests.retain(|_, waiting| now - waiting.asked_ts < self.request_ttl.as_secs_f64());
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
                    script_sha256: script_sha256.clone(),
                    why: why.to_owned(),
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

    /// The central's `ask_approval`: what a session asked through its overlord MCP tool, made a request of this node's
    /// ([`NodeApprovals::request`]), so the command a card shows is the one this node took from it. What the node
    /// refuses (a session it does not host, a command or why the card cannot show, too many waiting) is told to the
    /// session, which waits for an answer: its ask reached no card and nothing will run.
    pub async fn ask(&self, ask: AskApprovalBody) {
        let asked = self
            .request(&ask.session, &ask.command, ask.script_sha256, &ask.why)
            .await;
        let refused = match asked {
            Ok(request) => {
                tracing::info!("node: {} asked for approval {request}", ask.session);
                return;
            }
            Err(e) => e,
        };
        let text = format!(
            "Your approval request was refused on this node: {}. It reached no card and will not run.\n{}",
            refused.message(),
            ask.command
        );
        if let Err(e) = self.backend.notify(&ask.session, &text).await {
            tracing::warn!(
                "node: tell {} its approval request was refused ({}): {}",
                ask.session,
                refused.message(),
                e.message()
            );
        }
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
                            of: of.clone(),
                            request: request.to_owned(),
                            session: taken.session,
                            command: taken.command,
                            cwd: taken.cwd,
                            script_sha256: taken.script_sha256,
                            why: taken.why,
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

    /// Tell the central its `run` frame `of` ended as `code` (`op_failed`, `prompt_cancelled`): a typed answer, whose
    /// `detail` carries nothing the user typed.
    fn answer_run(&self, of: &FrameId, code: ErrorCode, detail: String) {
        tracing::warn!("node: run {}: {}: {detail}", of.0, code.as_str());
        let body = Body::Error(ErrorBody {
            code,
            of: Some(of.clone()),
            majors: Vec::new(),
            detail,
        });
        if let Err(full) = self.uplink.send(body) {
            tracing::warn!("node: the answer to run {} is dropped: {full}", of.0);
        }
    }

    /// Run an approved command once the user approved it again on the node's own screen ([`ApprovedRun::confirm_text`]
    /// within [`LOCAL_CONFIRM_WITHIN`]), in its session's directory, with no stdin and at most
    /// `nodes.approval-run-seconds`, then tell the session how it went: its exit code and the end of its output. A
    /// confirm denied, cancelled or unanswered runs nothing and is answered to the central (`prompt_cancelled`); a node
    /// with no confirm runs nothing (`op_failed`); both are told to the session. With a [`PasswordPrompt`], a `sudo` in
    /// it asks for the password in the node's own dialog; a cancelled dialog is answered to the central
    /// (`prompt_cancelled`) and told to the session. A prompt directory that cannot be made runs nothing (`op_failed`).
    pub async fn execute(&self, run: ApprovedRun) {
        if !self.confirmed(&run).await {
            return;
        }
        let call = Call::new(["/bin/sh", "-c", run.command.as_str()])
            .cwd(&run.cwd)
            .timeout(self.run_for);
        let (call, prompted) = match &self.prompt {
            None => (call, None),
            Some(prompt) => {
                let applied = prompt
                    .prepare(&run)
                    .and_then(|prompted| Ok((prompted.apply(call, &prompt.path)?, prompted)));
                match applied {
                    Ok((call, prompted)) => (call, Some(prompted)),
                    Err(e) => {
                        let why = format!(
                            "its password prompt could not be set up in {}: {e}",
                            prompt.runs_dir.display()
                        );
                        self.answer_run(&run.of, ErrorCode::OpFailed, why.clone());
                        self.tell(
                            &run.session,
                            &format!(
                                "Approval {}: the user approved this command, and it did not run: {why}.\n{}",
                                run.request, run.command
                            ),
                        )
                        .await;
                        return;
                    }
                }
            }
        };
        let ran = self.exec.run_async(&call).await;
        let cancelled = prompted.as_ref().is_some_and(PromptedRun::cancelled);
        drop(prompted);
        let ended = if ran.timed_out {
            format!("was stopped after {} s", self.run_for.as_secs())
        } else {
            format!("exited {}", ran.code)
        };
        let mut text = format!(
            "Approval {}: the user approved this command; it ran on this node in {} and {ended}.\n{}",
            run.request, run.cwd, run.command
        );
        if cancelled {
            self.answer_run(
                &run.of,
                ErrorCode::PromptCancelled,
                format!(
                    "the user cancelled the password prompt of request {}: what needed the password did not run",
                    run.request
                ),
            );
            text.push_str(
                "\nThe user cancelled its password prompt on this computer: what needed the password did not run. Ask \
                 again only if the user wants it.",
            );
        }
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
        self.tell(&run.session, &text).await;
    }

    /// Draw the node's own confirm of `run`: true when the user approved it, or with no dialog when this node's
    /// `nodes.exec` is `unattended` (the user approved the card in the central's panel). Otherwise nothing runs: the
    /// central hears why (`prompt_cancelled` for an answer of the user's or none in time, `op_failed` for a node with
    /// no confirm), and so does the session.
    async fn confirmed(&self, run: &ApprovedRun) -> bool {
        if crate::config::daemon::node_exec_mode(&self.env).is_ok_and(|m| m == ExecMode::Unattended)
        {
            return true;
        }
        let answer = self
            .approver
            .confirm(
                LOCAL_CONFIRM_TITLE,
                &run.confirm_text(),
                LOCAL_CONFIRM_WITHIN,
            )
            .await;
        let (code, why) = match answer {
            Confirmed::Approved => return true,
            Confirmed::Denied => (
                ErrorCode::PromptCancelled,
                "the user denied it in this node's own confirm".to_owned(),
            ),
            Confirmed::Cancelled => (
                ErrorCode::PromptCancelled,
                "the user cancelled this node's own confirm".to_owned(),
            ),
            Confirmed::TimedOut => (
                ErrorCode::PromptCancelled,
                format!(
                    "nobody answered this node's own confirm within {} s",
                    LOCAL_CONFIRM_WITHIN.as_secs()
                ),
            ),
            Confirmed::Unavailable => (
                ErrorCode::OpFailed,
                "this node has no local approver (overlord-vault-helper on macOS, with Touch ID or a Mac password), \
                 and an approved machine change runs on a node only once its user approves it there too"
                    .to_owned(),
            ),
        };
        self.answer_run(
            &run.of,
            code,
            format!("request {}: {why}: nothing ran", run.request),
        );
        self.tell(
            &run.session,
            &format!(
                "Approval {}: the central approved this command, and it did not run: {why}. It will not run; ask \
                 again only if the user wants it.\n{}",
                run.request, run.command
            ),
        )
        .await;
        false
    }

    /// Tell `session` how its run went; a session gone is only logged.
    async fn tell(&self, session: &str, text: &str) {
        if let Err(e) = self.backend.notify(session, text).await {
            tracing::warn!("node: tell {session} how its run went: {}", e.message());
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
