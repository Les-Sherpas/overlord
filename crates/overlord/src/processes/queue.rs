//! The processing queue as a runner sees it: queue a request, learn whether it is admitted or cancelled and whether
//! the queue is on, mark it done, remove it. [`FileQueue`] is the processes directory itself, which overlordd's pass
//! admits from; [`RemoteQueue`] is the same directory through overlordd (`overlord guard queue-*`, run through `POST
//! /api/verb` as the session's token proves it), so a runner never touches overlordd's state.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use overlord_core::Env;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::files::{
    Dispatch, Output, Request, claim_dispatch, is_admitted, is_cancelled, queueing, remove_request,
    write_cancel, write_done, write_output, write_request,
};

/// An enabled queue may promise to arbitrate dispatch and queued-only removal, or speak the legacy protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Off,
    Legacy,
    ClaimDispatch,
}

/// Where one request stands, and whether anyone admits at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueState {
    pub admitted: bool,
    pub cancelled: bool,
    pub queueing: bool,
}

impl QueueState {
    /// Whether a waiting runner stops waiting: admitted, cancelled, or nobody admits.
    fn settled(self) -> bool {
        self.admitted || self.cancelled || !self.queueing
    }
}

/// One processing queue. Its calls block: an async runner runs them off its runtime.
pub trait Queue: Send + Sync + std::fmt::Debug {
    /// Queue `request` as `id`; false when it could not be recorded.
    fn request(&self, id: &str, request: &Request) -> bool;
    /// Where `id` stands, at once when `wait` is zero, else once it settles or `wait` passed.
    fn state(&self, id: &str, wait: Duration) -> QueueState;
    /// The capability of a reachable enabled queue. No acknowledgement before enrollment means the caller runs direct.
    fn availability(&self) -> Availability;
    /// Compare dispatch with queued-only removal, with at most `remaining` time for a remote reply.
    fn claim_dispatch_within(&self, id: &str, remaining: Duration) -> Option<Dispatch>;
    fn done(&self, id: &str, code: i32);
    fn cancel(&self, id: &str);
    fn remove(&self, id: &str);
    /// Remove a request whose runner rejected a dispatch claim. A transport uses only the supplied
    /// grace, rather than waiting for the claim itself or using the ordinary removal allowance.
    fn remove_after_claim(&self, id: &str, grace: Duration) -> bool;
    /// The running command's output grew: its last lines, recorded with the time it was reported.
    fn output(&self, id: &str, tail: &[String]);
}

/// The processes directory, on overlordd's clock (epoch ms).
pub struct FileQueue {
    pub dir: PathBuf,
    pub now_ms: Box<dyn Fn() -> f64 + Send + Sync>,
}

impl std::fmt::Debug for FileQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileQueue")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl FileQueue {
    /// Arbitrate this claim at the daemon's file lock; there is no remote reply to time out here.
    pub(crate) fn claim_dispatch(&self, id: &str) -> Option<Dispatch> {
        match claim_dispatch(&self.dir, id, (self.now_ms)()) {
            Ok(dispatch) => Some(dispatch),
            Err(e) => {
                tracing::info!("processes: dispatch of {id} not claimed: {e}");
                None
            }
        }
    }

    pub(crate) fn remove_confirmed(&self, id: &str) -> bool {
        match remove_request(&self.dir, id) {
            Ok(()) => true,
            Err(e) => {
                tracing::info!("processes: removal of {id} not confirmed: {e}");
                false
            }
        }
    }
}

/// How often a waiting [`FileQueue::state`] looks again.
const LOOK: Duration = Duration::from_millis(50);

impl Queue for FileQueue {
    fn request(&self, id: &str, request: &Request) -> bool {
        match write_request(&self.dir, id, request) {
            Ok(()) => true,
            Err(e) => {
                tracing::info!("processes: request {id} not recorded: {e}");
                false
            }
        }
    }

    fn state(&self, id: &str, wait: Duration) -> QueueState {
        let until = Instant::now() + wait;
        loop {
            let state = QueueState {
                admitted: is_admitted(&self.dir, id),
                cancelled: is_cancelled(&self.dir, id),
                queueing: queueing(&self.dir, (self.now_ms)()),
            };
            let now = Instant::now();
            if state.settled() || now >= until {
                return state;
            }
            std::thread::sleep(LOOK.min(until - now));
        }
    }

    fn availability(&self) -> Availability {
        if queueing(&self.dir, (self.now_ms)()) {
            Availability::ClaimDispatch
        } else {
            Availability::Off
        }
    }

    fn claim_dispatch_within(&self, id: &str, remaining: Duration) -> Option<Dispatch> {
        if remaining.is_zero() {
            return None;
        }
        self.claim_dispatch(id)
    }

    fn done(&self, id: &str, code: i32) {
        write_done(&self.dir, id, code);
    }

    fn cancel(&self, id: &str) {
        let _ = write_cancel(&self.dir, id);
    }

    fn remove(&self, id: &str) {
        self.remove_confirmed(id);
    }

    fn remove_after_claim(&self, id: &str, grace: Duration) -> bool {
        !grace.is_zero() && self.remove_confirmed(id)
    }

    fn output(&self, id: &str, tail: &[String]) {
        let output = Output {
            at_ms: (self.now_ms)(),
            tail: tail.to_vec(),
        };
        if let Err(e) = write_output(&self.dir, id, &output) {
            tracing::info!("processes: output of {id} not recorded: {e}");
        }
    }
}

/// The queue through overlordd, in workspace `key`. No response before enrollment reads as no queue; after
/// enrollment into a dispatch-capable queue, transport uncertainty cannot authorize dispatch.
#[derive(Debug, Clone)]
pub struct RemoteQueue {
    pub env: Env,
    pub key: String,
}

/// The usual remote allowance, in addition to a state's own wait.
const SLACK: Duration = Duration::from_secs(10);

impl RemoteQueue {
    fn run(
        &self,
        verb: &str,
        id: Option<&str>,
        more: &[String],
        timeout: Duration,
    ) -> Option<Value> {
        let mut argv = vec![
            "guard".to_owned(),
            verb.to_owned(),
            "--project".to_owned(),
            self.key.clone(),
        ];
        if let Some(id) = id {
            argv.extend(["--id".to_owned(), id.to_owned()]);
        }
        argv.extend_from_slice(more);
        let (code, out) = crate::client::run_remote(&self.env, &argv, timeout).ok()?;
        (code == 0)
            .then(|| serde_json::from_str(&out).ok())
            .flatten()
    }

    fn mark_removed(&self, id: &str, timeout: Duration) -> bool {
        self.run("queue-mark", Some(id), &["--remove".to_owned()], timeout)
            .and_then(|v| v.get("ok").and_then(Value::as_bool))
            == Some(true)
    }
}

fn queue_availability(reply: Option<&Value>) -> Availability {
    let Some(reply) = reply.filter(|v| v.get("queueing").and_then(Value::as_bool) == Some(true))
    else {
        return Availability::Off;
    };
    if reply.get("claim_dispatch").and_then(Value::as_bool) == Some(true) {
        Availability::ClaimDispatch
    } else {
        Availability::Legacy
    }
}

impl Queue for RemoteQueue {
    fn request(&self, id: &str, request: &Request) -> bool {
        let mut more = vec![
            "--command".to_owned(),
            request.command.clone(),
            "--cwd".to_owned(),
            request.cwd.clone(),
            "--pid".to_owned(),
            request.pid.to_string(),
        ];
        if let Some(port) = request.port {
            more.extend(["--port".to_owned(), port.to_string()]);
        }
        if request.service {
            more.push("--service".to_owned());
        }
        if let Some(on_move) = &request.on_move {
            more.extend(["--on-move".to_owned(), on_move.clone()]);
        }
        if request.claim_dispatch {
            more.push("--claim-dispatch".to_owned());
        }
        self.run("queue-request", Some(id), &more, SLACK)
            .and_then(|v| v.get("ok").and_then(Value::as_bool))
            == Some(true)
    }

    fn state(&self, id: &str, wait: Duration) -> QueueState {
        let more = ["--wait-ms".to_owned(), wait.as_millis().to_string()];
        self.run("queue-state", Some(id), &more, wait + SLACK)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    fn availability(&self) -> Availability {
        let reply = self.run("queue-on", None, &[], SLACK);
        queue_availability(reply.as_ref())
    }

    fn claim_dispatch_within(&self, id: &str, remaining: Duration) -> Option<Dispatch> {
        if remaining.is_zero() {
            return None;
        }
        self.run("queue-claim", Some(id), &[], remaining.min(SLACK))
            .and_then(|v| serde_json::from_value(v).ok())
    }

    fn done(&self, id: &str, code: i32) {
        self.run(
            "queue-mark",
            Some(id),
            &["--done".to_owned(), code.to_string()],
            SLACK,
        );
    }

    fn cancel(&self, id: &str) {
        self.run("queue-mark", Some(id), &["--cancel".to_owned()], SLACK);
    }

    fn remove(&self, id: &str) {
        self.mark_removed(id, SLACK);
    }

    fn remove_after_claim(&self, id: &str, grace: Duration) -> bool {
        !grace.is_zero() && self.mark_removed(id, grace)
    }

    fn output(&self, id: &str, tail: &[String]) {
        let lines = serde_json::to_string(tail).unwrap_or_else(|_| "[]".to_owned());
        self.run(
            "queue-mark",
            Some(id),
            &["--output".to_owned(), lines],
            SLACK,
        );
    }
}
