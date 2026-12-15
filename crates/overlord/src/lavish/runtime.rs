//! The lavish server overlordd runs for itself: on demand (the first publish or view, and again after it stopped),
//! on 127.0.0.1 and a free port, with its own state dir. `Lavish::ensure` answers a running server's port or starts one,
//! one start at a time; the child is watched, its exits accounted (a clean exit, idle or after the last session ended, is
//! normal; three failed starts or crashes within a minute of their starts are a failure `ensure` then refuses for five
//! minutes), and `shutdown` stops it on overlordd's own stop.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::exec::{Exec, RealExec};
use overlord_core::http::HttpClient;
use overlord_core::{Clock, Env, Error};
use rustix::process::{Pid, Signal, kill_process};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::sync::{oneshot, watch};

use super::adapter;
use super::capability::{Capabilities, Grant};
use super::status::{self, Status};
use super::tools::Tools;
use crate::locks::lock;
use crate::tool_pins::{self, Kind};

/// An exit within this many seconds of its start is a quick one.
pub const QUICK_EXIT: f64 = 60.0;
/// This many quick exits in a row make the server failing.
pub const QUICK_EXITS: usize = 3;
/// How long `ensure` refuses once the server is failing.
pub const REFUSE_FOR: f64 = 300.0;
/// How many of the child's last lines are kept for an error message.
const TAIL_LINES: usize = 20;

/// Where the server listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
}

impl Endpoint {
    /// `http://127.0.0.1:<port>`.
    pub fn origin(&self) -> String {
        adapter::origin_of(self.port)
    }
}

/// How long [`Lavish::lost`] waits for a server's exit to be seen before it kills the server.
const LOST_EXIT_WAIT: Duration = Duration::from_secs(2);
/// How long a SIGKILL is given to show as the server's exit.
const KILL_GRACE: Duration = Duration::from_secs(1);

/// How long each wait of a start and a stop lasts.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub ready_within: Duration,
    pub ready_poll: Duration,
    /// After `/shutdown`, the wait before SIGTERM.
    pub term_after: Duration,
    /// After `/shutdown`, the wait before SIGKILL.
    pub kill_after: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            ready_within: Duration::from_secs(10),
            ready_poll: Duration::from_millis(100),
            term_after: Duration::from_secs(2),
            kill_after: Duration::from_secs(5),
        }
    }
}

/// What one start runs.
#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The whole environment: nothing of overlordd's is inherited.
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sig {
    Term,
    Kill,
}

/// The last lines the child wrote, newest last.
pub type Tail = Arc<Mutex<VecDeque<String>>>;

/// A started child: its pid, its exit (the code; none when a signal ended it), how to signal it and what it said last.
pub struct Spawned {
    pub pid: u32,
    pub exited: oneshot::Receiver<Option<i32>>,
    pub signal: Arc<dyn Fn(Sig) + Send + Sync>,
    pub tail: Tail,
}

impl std::fmt::Debug for Spawned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spawned")
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// How a server process is started: the real one runs node, a test's runs a fake.
pub trait Spawner: Send + Sync {
    /// The loopback port the server about to be started is told to listen on.
    fn free_port(&self) -> Result<u16, Error>;
    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error>;
}

/// Starts `spec.program` as a child of overlordd: its environment cleared to `spec.env`, no stdin, stdout and stderr
/// logged line by line as `lavish: …`.
#[derive(Debug)]
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn free_port(&self) -> Result<u16, Error> {
        free_port()
    }

    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error> {
        let mut child = tokio::process::Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Unavailable(format!("{}: {e}", spec.program.display())))?;
        let pid = child.id().ok_or_else(|| {
            Error::Unavailable("lavish ended before it could be watched".to_owned())
        })?;
        let tail: Tail = Arc::default();
        if let Some(out) = child.stdout.take() {
            pump(out, Arc::clone(&tail));
        }
        if let Some(err) = child.stderr.take() {
            pump(err, Arc::clone(&tail));
        }
        let (tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            let code = child.wait().await.ok().and_then(|status| status.code());
            let _ = tx.send(code);
        });
        let signal: Arc<dyn Fn(Sig) + Send + Sync> = Arc::new(move |sig| {
            if let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
                let _ = kill_process(
                    pid,
                    match sig {
                        Sig::Term => Signal::TERM,
                        Sig::Kill => Signal::KILL,
                    },
                );
            }
        });
        Ok(Spawned {
            pid,
            exited: rx,
            signal,
            tail,
        })
    }
}

fn pump(stream: impl AsyncRead + Unpin + Send + 'static, tail: Tail) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!("lavish: {line}");
            let mut held = tail.lock().unwrap_or_else(PoisonError::into_inner);
            if held.len() == TAIL_LINES {
                held.pop_front();
            }
            held.push_back(line);
        }
    });
}

/// Which exits count against the server.
#[derive(Debug, Default)]
pub struct Accounting {
    quick: usize,
    refused_until: Option<f64>,
}

impl Accounting {
    /// Record an exit of a server started at `started`. A quick one counts; a longer run clears the count. The time
    /// refusing ends, when this was the [`QUICK_EXITS`]th in a row.
    pub fn exited(&mut self, started: f64, ended: f64) -> Option<f64> {
        if ended - started >= QUICK_EXIT {
            self.quick = 0;
            return None;
        }
        self.quick += 1;
        if self.quick < QUICK_EXITS {
            return None;
        }
        self.quick = 0;
        let until = ended + REFUSE_FOR;
        self.refused_until = Some(until);
        Some(until)
    }

    /// When refusing ends, if it is on at `now`.
    pub fn refused(&self, now: f64) -> Option<f64> {
        self.refused_until.filter(|until| *until > now)
    }
}

struct Server {
    port: u16,
    signal: Arc<dyn Fn(Sig) + Send + Sync>,
    gone: watch::Receiver<bool>,
}

#[derive(Default)]
struct Live {
    server: Option<Server>,
    accounting: Accounting,
    /// `shutdown` has begun: the exit that follows is no failure.
    stopping: bool,
    /// `shutdown` has run: no new server starts.
    closed: bool,
    reaped: bool,
    last_tail: Vec<String>,
}

type Handoffs = HashMap<String, Arc<tokio::sync::Mutex<()>>>;

/// A key's turn at the handoff: held until dropped. The key's lock leaves the map once nobody holds or waits on it, so
/// the map does not grow with every artifact ever framed.
#[derive(Debug)]
pub struct HandoffTurn {
    key: String,
    map: Arc<Mutex<Handoffs>>,
    lock: Arc<tokio::sync::Mutex<()>>,
    guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for HandoffTurn {
    fn drop(&mut self) {
        self.guard.take();
        let mut held = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        // The map's handle and this turn's own: no other holder or waiter has cloned the lock (they do so under this
        // map lock, so the count cannot move while it is held).
        if Arc::strong_count(&self.lock) == 2 {
            held.remove(&self.key);
        }
    }
}

/// overlordd's lavish: one per daemon, held in `ApiDeps`.
pub struct Lavish {
    env: Env,
    clock: Arc<dyn Clock>,
    exec: Arc<dyn Exec>,
    spawner: Arc<dyn Spawner>,
    timing: Timing,
    /// The version `ensure` starts and waits for instead of the pin's (`at_version`).
    version: Option<String>,
    http: HttpClient,
    start: tokio::sync::Mutex<()>,
    live: Arc<Mutex<Live>>,
    /// One lock per lavish key: a handoff and its load are one step lavish must see uninterrupted.
    handoffs: Arc<Mutex<Handoffs>>,
    /// What lets the user's web session read an artifact's content through the proxy.
    pub capabilities: Capabilities<Grant>,
}

impl std::fmt::Debug for Lavish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lavish").finish_non_exhaustive()
    }
}

fn pinned_version() -> String {
    tool_pins::get(Kind::Npm, "lavish-axi").map_or_else(String::new, |p| p.version.clone())
}

fn tail_of(tail: &Tail) -> Vec<String> {
    tail.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .cloned()
        .collect()
}

fn free_port() -> Result<u16, Error> {
    let listener = std::net::TcpListener::bind((adapter::LOOPBACK, 0))
        .map_err(|e| Error::Unavailable(format!("no free loopback port: {e}")))?;
    Ok(listener.local_addr().map_err(Error::internal)?.port())
}

/// How a child ended: its code, else a signal (or a watcher that lost it).
fn code_text(code: Option<i32>) -> String {
    code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"))
}

impl Lavish {
    /// The production runtime: node through `RealExec`, the server as a real child.
    pub fn new(env: &Env, clock: Arc<dyn Clock>) -> Lavish {
        Lavish::with(
            env,
            clock,
            Arc::new(RealExec::new(env.clone())),
            Arc::new(ProcessSpawner),
            Timing::default(),
        )
    }

    pub fn with(
        env: &Env,
        clock: Arc<dyn Clock>,
        exec: Arc<dyn Exec>,
        spawner: Arc<dyn Spawner>,
        timing: Timing,
    ) -> Lavish {
        let http = HttpClient::loopback(env);
        Lavish {
            env: env.clone(),
            clock,
            exec,
            spawner,
            timing,
            version: None,
            http,
            start: tokio::sync::Mutex::new(()),
            live: Arc::default(),
            handoffs: Arc::default(),
            capabilities: Capabilities::of_env(env),
        }
    }

    /// This runtime for lavish-axi `version` instead of the pinned one: the contract tests of a candidate version
    /// (`just lavish-upgrade-check`) are its only caller. The install is looked for under that version's own folder.
    #[must_use]
    pub fn at_version(mut self, version: &str) -> Lavish {
        self.version = Some(version.to_owned());
        self
    }

    /// The client every call to lavish goes through: loopback only, no proxy, no redirect.
    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    /// The server's address when one runs; never starts one.
    pub fn running(&self) -> Option<Endpoint> {
        lock(&self.live)
            .server
            .as_ref()
            .map(|s| Endpoint { port: s.port })
    }

    /// A running server's address, or a new server's: one start at a time, the callers behind it wait and share it.
    pub async fn ensure(&self) -> Result<Endpoint, Error> {
        let _one_start = self.start.lock().await;
        if lock(&self.live).closed {
            return Err(Error::Unavailable(
                "overlordd is stopping: lavish is not started".to_owned(),
            ));
        }
        if let Some(endpoint) = self.running() {
            return Ok(endpoint);
        }
        let now = self.clock.now();
        {
            let live = lock(&self.live);
            if let Some(until) = live.accounting.refused(now) {
                return Err(Error::Unavailable(format!(
                    "lavish keeps exiting right after it starts; not started again for {} s: {}",
                    (until - now).ceil(),
                    live.last_tail.join(" | ")
                )));
            }
        }
        let wanted = self.version.clone().unwrap_or_else(pinned_version);
        let tools = {
            let (env, exec, wanted) = (self.env.clone(), Arc::clone(&self.exec), wanted.clone());
            tokio::task::spawn_blocking(move || Tools::of_at(&env, exec.as_ref(), &wanted))
                .await
                .map_err(Error::internal)??
        };
        self.reap_stale(&tools).await;
        let port = self.spawner.free_port()?;
        let Spawned {
            pid,
            mut exited,
            signal,
            tail,
        } = self.spawner.spawn(&SpawnSpec {
            program: tools.node.clone(),
            args: tools.server_args(port),
            env: tools.server_env(),
        })?;
        let started = self.clock.now();
        // The flag: whether the child still runs (a refused or silent start is killed; one that exited is not signalled).
        let ready = tokio::select! {
            ready = self.await_ready(port, &wanted) => ready.map_err(|why| (why, true)),
            code = &mut exited => Err((format!("lavish exited ({}) before it was ready", code_text(code.ok().flatten())), false)),
        };
        let version = match ready {
            Ok(version) => version,
            Err((why, alive)) => {
                if alive {
                    signal(Sig::Kill);
                }
                let lines = tail_of(&tail);
                let refused = {
                    let mut live = lock(&self.live);
                    live.last_tail.clone_from(&lines);
                    live.accounting.exited(started, self.clock.now())
                };
                let said = if lines.is_empty() {
                    String::new()
                } else {
                    format!(": {}", lines.join(" | "))
                };
                // The third failed start in a row: the doctor's `lavish:` line says so until the refusal lapses.
                if let Some(until) = refused {
                    let failing = format!(
                        "exited {QUICK_EXITS} times within {QUICK_EXIT} s of starting: {why}{said}"
                    );
                    if let Err(e) = status::write(
                        &self.env,
                        &Status::Failing {
                            why: failing,
                            until,
                        },
                    ) {
                        tracing::info!("lavish: status not written: {}", e.message());
                    }
                }
                return Err(Error::Unavailable(format!(
                    "lavish was not ready: {why}{said}"
                )));
            }
        };
        let (gone_tx, gone_rx) = watch::channel(false);
        {
            let mut live = lock(&self.live);
            live.stopping = false;
            live.server = Some(Server {
                port,
                signal: Arc::clone(&signal),
                gone: gone_rx,
            });
        }
        if let Err(e) = status::write(
            &self.env,
            &Status::Running {
                version,
                port,
                pid,
                started_ts: started,
            },
        ) {
            tracing::info!("lavish: status not written: {}", e.message());
        }
        tokio::spawn(watch_exit(
            Arc::clone(&self.live),
            Arc::clone(&self.clock),
            self.env.clone(),
            exited,
            gone_tx,
            started,
            tail,
        ));
        Ok(Endpoint { port })
    }

    /// Polls `/health` until it is ready at the pin on loopback alone; the last thing it saw otherwise.
    async fn await_ready(&self, port: u16, pin: &str) -> Result<String, String> {
        let deadline = tokio::time::Instant::now() + self.timing.ready_within;
        loop {
            let seen = match adapter::health(&self.http, port, pin).await {
                Ok(health) => return Ok(health.version),
                // A wrong version or a listener beyond loopback will not mend: refuse at once.
                Err(why) if why.contains("pins.lock says") || why.contains("alone") => {
                    return Err(why);
                }
                Err(why) => why,
            };
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "not ready within {} s: {seen}",
                    self.timing.ready_within.as_secs_f64()
                ));
            }
            tokio::time::sleep(self.timing.ready_poll).await;
        }
    }

    /// A server a dead overlordd left on this state dir (its status file still names it) holds lavish's state: asked to
    /// stop, once, before this overlordd starts its own.
    async fn reap_stale(&self, tools: &Tools) {
        {
            let mut live = lock(&self.live);
            if live.reaped {
                return;
            }
            live.reaped = true;
        }
        let Some(Status::Running { port, .. }) = status::read(&self.env) else {
            return;
        };
        let ours = std::fs::canonicalize(tools.state_dir()).ok();
        let held = adapter::health_of_any_version(&self.http, port).await;
        // Any version of lavish-axi: one a previous overlordd started at an older pin holds the state just the same.
        if let Ok(health) = held
            && ours.is_some()
            && ours == std::fs::canonicalize(&health.state_dir).ok()
        {
            adapter::shutdown(&self.http, port).await;
            for _ in 0..40 {
                if adapter::health_of_any_version(&self.http, port)
                    .await
                    .is_err()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            tracing::info!(
                "lavish: stopped a server (lavish-axi {}) left on port {port}",
                health.version
            );
        }
        status::clear(&self.env);
    }

    /// The turn of `key`'s handshake: held from `chrome-loads/begin` to `artifact-loads/begin`, since a second handoff
    /// between them supersedes the first (409 `superseded`). Two frames of one artifact take turns; other artifacts do not
    /// wait.
    pub async fn handoff(&self, key: &str) -> HandoffTurn {
        let lock = {
            let mut held = self.handoffs.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(held.entry(key.to_owned()).or_default())
        };
        let mut turn = HandoffTurn {
            key: key.to_owned(),
            map: Arc::clone(&self.handoffs),
            lock: Arc::clone(&lock),
            guard: None,
        };
        turn.guard = Some(lock.lock_owned().await);
        turn
    }

    /// How many keys have a handoff lock held or waited on now.
    #[cfg(test)]
    pub fn handoff_keys(&self) -> usize {
        self.handoffs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// A call to the server on `endpoint` found nothing listening ([`adapter::gone`]): it exited and its exit is not seen
    /// yet. Waits up to [`LOST_EXIT_WAIT`] for that exit (counted as `watch_exit` counts any), else kills it as stopped on purpose; the
    /// next `ensure` then starts another. Nothing when another server already runs.
    pub async fn lost(&self, endpoint: &Endpoint) {
        let (signal, mut gone) = {
            let live = lock(&self.live);
            let Some(server) = live.server.as_ref().filter(|s| s.port == endpoint.port) else {
                return;
            };
            (Arc::clone(&server.signal), server.gone.clone())
        };
        if tokio::time::timeout(LOST_EXIT_WAIT, gone.wait_for(|gone| *gone))
            .await
            .is_ok()
        {
            return;
        }
        lock(&self.live).stopping = true;
        signal(Sig::Kill);
        let _ = tokio::time::timeout(KILL_GRACE, gone.wait_for(|gone| *gone)).await;
    }

    /// overlordd's stop: `POST /shutdown {reason: "stop"}`, SIGTERM after `term_after`, SIGKILL after `kill_after`.
    pub async fn shutdown(&self) {
        // Behind a start in progress, which then finishes with its server running to be stopped here, and before any
        // start that is waiting: that one finds `closed`.
        let _one_start = self.start.lock().await;
        let (port, signal, mut gone) = {
            let mut live = lock(&self.live);
            live.closed = true;
            let Some(server) = &live.server else {
                return;
            };
            let held = (server.port, Arc::clone(&server.signal), server.gone.clone());
            live.stopping = true;
            held
        };
        let asked = tokio::time::timeout(self.timing.term_after, async {
            adapter::shutdown(&self.http, port).await;
            let _ = gone.wait_for(|gone| *gone).await;
        })
        .await;
        if asked.is_ok() {
            return;
        }
        signal(Sig::Term);
        let more = self
            .timing
            .kill_after
            .saturating_sub(self.timing.term_after);
        if tokio::time::timeout(more, gone.wait_for(|gone| *gone))
            .await
            .is_ok()
        {
            return;
        }
        signal(Sig::Kill);
        let _ = tokio::time::timeout(KILL_GRACE, gone.wait_for(|gone| *gone)).await;
    }
}

async fn watch_exit(
    live: Arc<Mutex<Live>>,
    clock: Arc<dyn Clock>,
    env: Env,
    exited: oneshot::Receiver<Option<i32>>,
    gone: watch::Sender<bool>,
    started: f64,
    tail: Tail,
) {
    let code = exited.await.ok().flatten();
    let ended = clock.now();
    let lines = tail_of(&tail);
    let refused = {
        let mut live = lock(&live);
        live.server = None;
        live.last_tail.clone_from(&lines);
        // A clean exit (code 0) is lavish's own decision: its idle timer (30 minutes after it started, whatever was
        // served meanwhile) or the end of its last session (`POST /api/end`, which `service::end` sends). Only a crash
        // (another code, or a signal overlordd did not send) counts against the server.
        if live.stopping || code == Some(0) {
            None
        } else {
            live.accounting.exited(started, ended)
        }
    };
    match refused {
        Some(until) => {
            let why = format!(
                "exited {QUICK_EXITS} times within {QUICK_EXIT} s of starting: {}",
                lines.join(" | ")
            );
            let _ = status::write(&env, &Status::Failing { why, until });
        }
        None => status::clear(&env),
    }
    tracing::info!("lavish: exited ({})", code_text(code));
    let _ = gone.send(true);
}
