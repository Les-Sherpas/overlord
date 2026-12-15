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
    Output, Request, is_admitted, is_cancelled, queueing, remove_request, write_cancel, write_done,
    write_output, write_request,
};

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
    /// Whether runners queue at all: overlordd's heartbeat is fresh and the queue on.
    fn queueing(&self) -> bool;
    fn done(&self, id: &str, code: i32);
    fn cancel(&self, id: &str);
    fn remove(&self, id: &str);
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

    fn queueing(&self) -> bool {
        queueing(&self.dir, (self.now_ms)())
    }

    fn done(&self, id: &str, code: i32) {
        write_done(&self.dir, id, code);
    }

    fn cancel(&self, id: &str) {
        let _ = write_cancel(&self.dir, id);
    }

    fn remove(&self, id: &str) {
        remove_request(&self.dir, id);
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

/// The queue through overlordd, in workspace `key`. An overlordd it cannot reach reads as no queue: the runner runs
/// at once, as it does with no heartbeat.
#[derive(Debug, Clone)]
pub struct RemoteQueue {
    pub env: Env,
    pub key: String,
}

/// How long overlordd may take past a state's own wait.
const SLACK: Duration = Duration::from_secs(10);

impl RemoteQueue {
    fn run(&self, verb: &str, id: Option<&str>, more: &[String], wait: Duration) -> Option<Value> {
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
        let (code, out) = crate::client::run_remote(&self.env, &argv, wait + SLACK).ok()?;
        (code == 0)
            .then(|| serde_json::from_str(&out).ok())
            .flatten()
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
        self.run("queue-request", Some(id), &more, Duration::ZERO)
            .is_some()
    }

    fn state(&self, id: &str, wait: Duration) -> QueueState {
        let more = ["--wait-ms".to_owned(), wait.as_millis().to_string()];
        self.run("queue-state", Some(id), &more, wait)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    fn queueing(&self) -> bool {
        self.run("queue-on", None, &[], Duration::ZERO)
            .and_then(|v| v.get("queueing").and_then(Value::as_bool))
            .unwrap_or(false)
    }

    fn done(&self, id: &str, code: i32) {
        self.run(
            "queue-mark",
            Some(id),
            &["--done".to_owned(), code.to_string()],
            Duration::ZERO,
        );
    }

    fn cancel(&self, id: &str) {
        self.run(
            "queue-mark",
            Some(id),
            &["--cancel".to_owned()],
            Duration::ZERO,
        );
    }

    fn remove(&self, id: &str) {
        self.run(
            "queue-mark",
            Some(id),
            &["--remove".to_owned()],
            Duration::ZERO,
        );
    }

    fn output(&self, id: &str, tail: &[String]) {
        let lines = serde_json::to_string(tail).unwrap_or_else(|_| "[]".to_owned());
        self.run(
            "queue-mark",
            Some(id),
            &["--output".to_owned(), lines],
            Duration::ZERO,
        );
    }
}
