//! An in-process `omp --mode rpc-ui`: the frames of the real agent, no model, no process. [`FakeProcesses`] is the
//! supervisor's [`Processes`]: each spawn runs the agent on a thread over three socket pairs (stdin, stdout, stderr) and
//! a signal ends it as it ends a process (its exit status is that signal, or its code). It records
//! its argv and every line it receives to `$FAKE_AGENT_LOG`, one JSON object per line.
//!
//! The launch environment shapes it:
//!
//! - `FAKE_AGENT_LOG`: the record file. `FAKE_AGENT_SESSION`: the session file `get_state` reports (`/new` moves it to
//!   `<session>.new`, `new_session` to `<session>.fresh`).
//! - `FAKE_AGENT_SETTLED=false`: the session reads unsettled. `FAKE_AGENT_INTERRUPTED=1`: the `--resume`d session's
//!   previous process exited mid-turn (the agent closes that turn on load). `FAKE_AGENT_RESUME`: `ok` (default) or
//!   `nothing` (the agent's answer for a session with no user-authored message).
//! - `FAKE_AGENT_DIALOG`: a dialog raised on the first prompt, `form:<html>` or a method (`confirm`).
//!   `FAKE_AGENT_COMMANDS`: the extra commands listed, comma-separated. `FAKE_AGENT_HANG_COMMANDS=1`:
//!   `get_available_commands` is never answered. `FAKE_AGENT_VETO_NEW=1`: `new_session` is cancelled.
//! - `FAKE_AGENT_WITHHOLD_PROMPT` / `FAKE_AGENT_EXIT_PROMPT`: when the prompt starts with this text, record it as read
//!   but do not answer. The exit form also ends the child.
//!   `FAKE_AGENT_HANG_STATE_ON_RESUME=1`: the `--resume` child's `get_state` is not answered.
//! - `FAKE_AGENT_NO_READY=1`: no `ready` frame. `FAKE_AGENT_EXIT_ON_START=<code>`: exits with that code before `ready`.
//!   `FAKE_AGENT_IGNORE_SIGNALS=term|all`: SIGTERM, or every ending signal, leaves it running.
//!   `FAKE_AGENT_COMPOSER_PREDICTIONS=1`: the `ready` frame says `supportsComposerPredictions`, as a fork build's does.
//!   `FAKE_AGENT_COMPACTING=1` and `FAKE_AGENT_CONTEXT=<json>`: what `get_state` reports of compaction and context usage.
//! - Protocol v2 (see [`MAX_REASSEMBLED_BYTES`]): `FAKE_AGENT_V2=1`: the `ready` frame offers both versions and both
//!   frame caps, `negotiate_protocol` is agreed, and a `response` over [`MAX_FRAME_BYTES`] goes out as `rpc_chunk`
//!   lines. Without it the agent offers v1 alone, as every omp before this one did.
//!   `FAKE_AGENT_V2_REFUSE=1`: it still offers v2 but refuses the negotiation (the answer a child that does not speak
//!   the version would give). `FAKE_AGENT_ENTRIES_BYTES=<n>`: the `get_entries` answer carries an entry of `n` bytes,
//!   for an answer that overruns a line.
//! - A script ([`FakeProcesses::play`]) plays its turns on start or on each prompt; [`FakeProcesses::emit`],
//!   [`FakeProcesses::emit_raw`] and [`FakeProcesses::emit_stderr`] write what the agent never would.
//!
//! `set_event_filter` with a list forwards only those session event types. SIGSTOP holds the command loop until
//! SIGCONT; any other signal ends the agent, its exit read as that signal.

pub mod script;

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use overlord_core::Env;
use overlord_core::json::js_string;
use rustix::process::Signal;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, oneshot};

use crate::locks::lock;
use crate::rpc::supervisor::process::{Launch, Processes, Spawned};
use crate::rpc::supervisor::store::ProcessReader;
use script::{On, Script, now_ms, update};

/// The agent's cap on one response frame: past it, it answers its transport-limit error instead.
const MAX_FRAME_BYTES: usize = 1024 * 1024;
/// The largest logical frame the agent reassembles and sends under protocol v2 (omp's `MAX_RPC_REASSEMBLED_BYTES`):
/// past it, even v2 answers the transport-limit error instead of chunking.
const MAX_REASSEMBLED_BYTES: usize = 64 * 1024 * 1024;
/// The bytes of the logical frame one `rpc_chunk` line carries under protocol v2 (omp's `RPC_CHUNK_PAYLOAD_BYTES`).
const CHUNK_PAYLOAD_BYTES: usize = 256 * 1024;
/// The first pid [`FakeProcesses`] hands out.
const FIRST_PID: u32 = 41_000;

/// The processes of a test: one fake agent per spawn, none else.
#[derive(Debug)]
pub struct FakeProcesses {
    /// The only program that starts; any other path is "no such file".
    program: String,
    next_pid: AtomicU32,
    running: Arc<Mutex<HashMap<u32, Running>>>,
    script: Mutex<Option<Arc<Script>>>,
    withheld_resume_state: Arc<Notify>,
}

#[derive(Debug)]
struct Running {
    argv: Vec<String>,
    fake: Arc<Fake>,
}

impl FakeProcesses {
    /// A host whose `program` is the agent.
    pub fn new(program: &str) -> Arc<FakeProcesses> {
        Arc::new(FakeProcesses {
            program: program.to_owned(),
            next_pid: AtomicU32::new(FIRST_PID),
            running: Arc::new(Mutex::new(HashMap::new())),
            script: Mutex::new(None),
            withheld_resume_state: Arc::new(Notify::new()),
        })
    }

    /// Wait for a resumed child to read a deliberately unanswered `get_state`.
    pub async fn withheld_resume_state(&self) {
        self.withheld_resume_state.notified().await;
    }

    /// Every agent spawned from now on plays `script`.
    pub fn play(&self, script: Script) {
        *lock(&self.script) = Some(Arc::new(script));
    }

    /// True while `pid` is a running agent.
    pub fn alive(&self, pid: u32) -> bool {
        lock(&self.running).contains_key(&pid)
    }

    /// `frame` on the stdout of agent `pid`, as if the agent had written it.
    pub fn emit(&self, pid: u32, frame: &Value) {
        self.agent(pid).send(frame);
    }

    /// `line` on the stdout of agent `pid`, whatever it is.
    pub fn emit_raw(&self, pid: u32, line: &str) {
        self.agent(pid).send_raw(line);
    }

    /// `line` on the stderr of agent `pid`.
    pub fn emit_stderr(&self, pid: u32, line: &str) {
        self.agent(pid).eprint(line);
    }

    fn agent(&self, pid: u32) -> Arc<Fake> {
        let found = lock(&self.running).get(&pid).map(|r| Arc::clone(&r.fake));
        assert!(found.is_some(), "no fake agent has pid {pid}");
        found.unwrap()
    }
}

impl ProcessReader for FakeProcesses {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        lock(&self.running).get(&pid).map(|r| r.argv.clone())
    }
}

impl Processes for FakeProcesses {
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned> {
        let program = launch.argv.first().map_or("", String::as_str);
        if program != self.program || !Path::new(launch.cwd).is_dir() {
            return Err(io::Error::from_raw_os_error(2));
        }
        let pid = self.next_pid.fetch_add(1, Ordering::Relaxed);
        let (stdin_host, stdin_agent) = UnixStream::pair()?;
        let (stdout_agent, stdout_host) = UnixStream::pair()?;
        let (stderr_agent, stderr_host) = UnixStream::pair()?;
        for end in [&stdin_host, &stdout_host, &stderr_host] {
            end.set_nonblocking(true)?;
        }
        let env = launch
            .env
            .iter()
            .fold(Env::empty(), |env, (name, value)| env.with(name, value));
        let fake = Arc::new(Fake::new(
            pid,
            &env,
            launch.cwd,
            stdout_agent,
            stderr_agent,
            stdin_agent.try_clone()?,
        ));
        let argv: Vec<String> = launch.argv.get(1..).unwrap_or_default().to_vec();
        lock(&self.running).insert(
            pid,
            Running {
                argv: launch.argv.to_vec(),
                fake: Arc::clone(&fake),
            },
        );
        let (ended, exit) = oneshot::channel();
        let running = Arc::clone(&self.running);
        let script = lock(&self.script).clone();
        let withheld_resume_state = Arc::clone(&self.withheld_resume_state);
        thread::Builder::new()
            .name(format!("fake-agent-{pid}"))
            .spawn(move || {
                let code = run(
                    &fake,
                    &env,
                    &argv,
                    stdin_agent,
                    script,
                    &withheld_resume_state,
                );
                fake.close_pipes();
                let status = match fake.killed_by() {
                    Some(signal) => ExitStatus::from_raw(signal),
                    None => ExitStatus::from_raw(code << 8),
                };
                lock(&running).remove(&pid);
                let _ = ended.send(status);
            })?;
        Ok(Spawned {
            pid,
            stdin: Box::new(tokio::net::UnixStream::from_std(stdin_host)?),
            stdout: Box::new(tokio::net::UnixStream::from_std(stdout_host)?),
            stderr: Box::new(tokio::net::UnixStream::from_std(stderr_host)?),
            exit: Box::pin(async move {
                exit.await
                    .map_err(|_| io::Error::other("the fake agent vanished"))
            }),
        })
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        let fake = lock(&self.running).get(&pid).map(|r| Arc::clone(&r.fake));
        match fake {
            Some(fake) => {
                fake.signal(signal);
                true
            }
            None => false,
        }
    }
}

/// What a signal did to the agent: it runs, is held, or has ended.
#[derive(Debug, Default)]
struct Life {
    killed: Option<i32>,
    stopped: bool,
}

/// Which signals that end a process the agent shrugs off: SIGTERM only, or every one (a process in uninterruptible
/// sleep).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ignore {
    Nothing,
    Term,
    Everything,
}

/// The environment the fake reads, once.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // one per boolean variable
struct Config {
    log: Option<PathBuf>,
    settled: bool,
    interrupted: bool,
    resume: String,
    dialog: Option<String>,
    commands: Vec<String>,
    hang_commands: bool,
    withhold_prompt: Option<String>,
    exit_prompt: Option<String>,
    veto_new: bool,
    no_ready: bool,
    exit_on_start: Option<i32>,
    ignore: Ignore,
    compacting: bool,
    composer_predictions: bool,
    context: Option<Value>,
    v2: bool,
    refuse_v2: bool,
    legacy_thinking: bool,
    entries_bytes: Option<usize>,
    owner_review_cache: Option<PathBuf>,
}

impl Config {
    fn from_env(env: &Env) -> Config {
        Config {
            log: env.get("FAKE_AGENT_LOG").map(PathBuf::from),
            settled: env.raw("FAKE_AGENT_SETTLED") != Some("false"),
            interrupted: env.raw("FAKE_AGENT_INTERRUPTED") == Some("1"),
            resume: env.raw("FAKE_AGENT_RESUME").unwrap_or("ok").to_owned(),
            dialog: env.raw("FAKE_AGENT_DIALOG").map(str::to_owned),
            commands: env
                .raw("FAKE_AGENT_COMMANDS")
                .unwrap_or_default()
                .split(',')
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
            hang_commands: env.raw("FAKE_AGENT_HANG_COMMANDS") == Some("1"),
            withhold_prompt: env.raw("FAKE_AGENT_WITHHOLD_PROMPT").map(str::to_owned),
            exit_prompt: env.raw("FAKE_AGENT_EXIT_PROMPT").map(str::to_owned),
            veto_new: env.raw("FAKE_AGENT_VETO_NEW") == Some("1"),
            no_ready: env.raw("FAKE_AGENT_NO_READY") == Some("1"),
            exit_on_start: env
                .raw("FAKE_AGENT_EXIT_ON_START")
                .and_then(|code| code.parse().ok()),
            ignore: match env.raw("FAKE_AGENT_IGNORE_SIGNALS") {
                Some("term") => Ignore::Term,
                Some("all") => Ignore::Everything,
                _ => Ignore::Nothing,
            },
            compacting: env.raw("FAKE_AGENT_COMPACTING") == Some("1"),
            composer_predictions: env.raw("FAKE_AGENT_COMPOSER_PREDICTIONS") == Some("1"),
            context: env
                .raw("FAKE_AGENT_CONTEXT")
                .and_then(|json| serde_json::from_str(json).ok()),
            v2: env.raw("FAKE_AGENT_V2") == Some("1"),
            refuse_v2: env.raw("FAKE_AGENT_V2_REFUSE") == Some("1"),
            legacy_thinking: env.raw("FAKE_AGENT_LEGACY_THINKING") == Some("1"),
            entries_bytes: env
                .raw("FAKE_AGENT_ENTRIES_BYTES")
                .and_then(|n| n.parse().ok()),
            owner_review_cache: env.get("FAKE_AGENT_OWNER_REVIEW_CACHE").map(PathBuf::from),
        }
    }
}

/// What the commands and the turns share.
#[derive(Debug)]
struct State {
    /// The session file `get_state` reports.
    session: Option<String>,
    /// The session event types forwarded: `None` all of them.
    filter: Option<HashSet<String>>,
    /// `{id, name, provider}`, as `get_state` and `get_model_picker` shape it.
    model: Value,
    thinking: Option<String>,
    asked: bool,
    next_message: u64,
    /// The next scripted turn a prompt plays (`On::Prompt`).
    next_turn: usize,
    /// The session's cwd: the launch's, until a `/move` to an existing directory.
    cwd: String,
    steering: Vec<String>,
    follow_up: Vec<String>,
    /// The protocol version the encoder speaks: 1 until a `negotiate_protocol` is agreed, 2 after.
    protocol: u8,
    /// Chunk ids handed out (`rpc-<n>`), as the agent's own counter.
    chunks: u64,
}

impl State {
    fn set_thinking(&mut self, level: &str) {
        self.thinking = (level != "inherit").then(|| level.to_owned());
    }

    fn effective_thinking(&self) -> Option<&str> {
        match self.thinking.as_deref() {
            Some("auto") => Some("medium"),
            level => level,
        }
    }
}

#[derive(Debug)]
struct Fake {
    config: Config,
    drop_review_lookup: AtomicBool,
    pid: u32,
    out: Mutex<Option<UnixStream>>,
    err: Mutex<Option<UnixStream>>,
    /// A handle on the agent's stdin: a signal that ends the agent shuts it down to wake the blocked read.
    stdin: UnixStream,
    state: Mutex<State>,
    life: Mutex<Life>,
    wake: Condvar,
}

/// Append `text` to `path`.
fn append(path: &Path, text: &str) {
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    assert!(
        written.is_ok(),
        "fake agent: {}: {written:?}",
        path.display()
    );
}

/// `new Date(ms).toISOString()`.
fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(
        |_| String::new(),
        |t| t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
    )
}

/// A prompt's `prompt_result`; `id` left out when the prompt had none.
fn prompt_result(id: Option<&Value>, status: &str) -> Value {
    let mut frame = Map::new();
    frame.insert("agentInvoked".to_owned(), Value::Bool(true));
    if let Some(id) = id {
        frame.insert("id".to_owned(), id.clone());
    }
    frame.insert("sessionSettled".to_owned(), Value::Bool(true));
    frame.insert("status".to_owned(), Value::from(status));
    frame.insert("type".to_owned(), Value::from("prompt_result"));
    Value::Object(frame)
}

/// `{key: value}` for each present value, in order.
fn present(fields: &[(&str, Option<&Value>)]) -> Value {
    Value::Object(
        fields
            .iter()
            .filter_map(|(key, value)| Some(((*key).to_owned(), (*value)?.clone())))
            .collect(),
    )
}

/// `Date.now() + n`: a message's timestamp, `n` keeping two messages of one millisecond apart.
fn stamp(n: u64) -> i64 {
    now_ms().saturating_add(i64::try_from(n).unwrap_or(i64::MAX))
}

impl script::Io for Fake {
    fn emit(&self, frame: Value) {
        let passes = {
            let state = lock(&self.state);
            match (&state.filter, frame.get("type").and_then(Value::as_str)) {
                (None, _) => true,
                (Some(types), Some(kind)) => types.contains(kind),
                (Some(_), None) => false,
            }
        };
        if passes {
            self.send(&frame);
        }
    }

    fn next_message(&self) -> u64 {
        let mut state = lock(&self.state);
        state.next_message += 1;
        state.next_message
    }

    fn alive(&self) -> bool {
        lock(&self.life).killed.is_none()
    }

    fn sleep(&self, wait: Duration) {
        if wait.is_zero() {
            return;
        }
        drop(
            self.wake
                .wait_timeout_while(lock(&self.life), wait, |life| life.killed.is_none())
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

impl Fake {
    fn new(
        pid: u32,
        env: &Env,
        cwd: &str,
        out: UnixStream,
        err: UnixStream,
        stdin: UnixStream,
    ) -> Fake {
        Fake {
            config: Config::from_env(env),
            drop_review_lookup: AtomicBool::new(
                env.raw("FAKE_AGENT_DROP_REVIEW_LOOKUP") == Some("1"),
            ),
            pid,
            out: Mutex::new(Some(out)),
            err: Mutex::new(Some(err)),
            stdin,
            state: Mutex::new(State {
                session: env.raw("FAKE_AGENT_SESSION").map(str::to_owned),
                filter: None,
                model: json!({ "id": "one", "name": "Fake One", "provider": "fake" }),
                thinking: Some("off".to_owned()),
                asked: false,
                next_message: 0,
                next_turn: 0,
                cwd: cwd.to_owned(),
                steering: Vec::new(),
                follow_up: Vec::new(),
                protocol: 1,
                chunks: 0,
            }),
            life: Mutex::new(Life::default()),
            wake: Condvar::new(),
        }
    }

    /// A signal reaches the agent: SIGSTOP holds it, SIGCONT lets it go on, any other ends it.
    fn signal(&self, signal: Signal) {
        let ended = {
            let mut life = lock(&self.life);
            let ignored = match self.config.ignore {
                Ignore::Nothing => false,
                Ignore::Term => signal == Signal::TERM,
                Ignore::Everything => true,
            };
            if signal == Signal::STOP {
                life.stopped = true;
            } else if signal == Signal::CONT {
                life.stopped = false;
            } else if life.killed.is_none() && !ignored {
                life.killed = Some(signal.as_raw());
            }
            life.killed.is_some()
        };
        self.wake.notify_all();
        if ended {
            self.close_pipes();
            let _ = self.stdin.shutdown(std::net::Shutdown::Both);
        }
    }

    fn killed_by(&self) -> Option<i32> {
        lock(&self.life).killed
    }

    /// The agent's ends of stdout and stderr closed: the host reads their end.
    fn close_pipes(&self) {
        lock(&self.out).take();
        lock(&self.err).take();
    }

    /// Waits while the agent is held; false once it has ended.
    fn gate(&self) -> bool {
        let life = self
            .wake
            .wait_while(lock(&self.life), |life| {
                life.stopped && life.killed.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        life.killed.is_none()
    }

    fn eprint(&self, line: &str) {
        if let Some(err) = lock(&self.err).as_mut() {
            let _ = err.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// One raw line out, as the child's stdout carries it.
    fn send_raw(&self, line: &str) {
        if let Some(out) = lock(&self.out).as_mut() {
            let _ = out.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// A frame out, whatever the filter: one write of the line and its newline. A response over the agent's cap goes
    /// out as the agent sends it: its transport-limit error under v1, `rpc_chunk` lines under a negotiated v2, and
    /// its transport-limit error again when even v2 would exceed the reassembly ceiling.
    fn send(&self, frame: &Value) {
        let line = frame.to_string();
        if frame.get("type").and_then(Value::as_str) != Some("response")
            || line.len() <= MAX_FRAME_BYTES
        {
            self.write(&line);
            return;
        }
        let protocol = lock(&self.state).protocol;
        if protocol == 2 && line.len() <= MAX_REASSEMBLED_BYTES {
            self.chunk(&line);
            return;
        }
        self.write(
            &present(&[
                ("command", frame.get("command")),
                (
                    "error",
                    Some(&Value::from("RPC response exceeded the transport limit")),
                ),
                ("id", frame.get("id")),
                ("success", Some(&Value::Bool(false))),
                ("type", Some(&Value::from("response"))),
            ])
            .to_string(),
        );
    }

    /// One line out, with its newline.
    fn write(&self, line: &str) {
        if let Some(out) = lock(&self.out).as_mut() {
            let _ = out.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// `json` as the `rpc_chunk` lines the agent sends under v2: `chunkId` `rpc-<n>`, `count` slices of
    /// [`CHUNK_PAYLOAD_BYTES`] bytes each.
    fn chunk(&self, json: &str) {
        let bytes = json.as_bytes();
        let count = bytes.len().div_ceil(CHUNK_PAYLOAD_BYTES);
        let chunk_id = {
            let mut state = lock(&self.state);
            state.chunks += 1;
            format!("rpc-{}", state.chunks)
        };
        for index in 0..count {
            let start = index * CHUNK_PAYLOAD_BYTES;
            let end = (start + CHUNK_PAYLOAD_BYTES).min(bytes.len());
            self.write(
                &json!({
                    "byteLength": bytes.len(),
                    "chunkId": chunk_id,
                    "count": count,
                    "data": base64::engine::general_purpose::STANDARD.encode(&bytes[start..end]),
                    "index": index,
                    "type": "rpc_chunk",
                })
                .to_string(),
            );
        }
    }

    fn reply(&self, id: Option<&Value>, command: &str, data: Option<Value>, error: Option<String>) {
        let mut frame = Map::new();
        frame.insert("command".to_owned(), Value::from(command));
        let success = error.is_none();
        if let Some(data) = data {
            frame.insert("data".to_owned(), data);
        }
        if let Some(error) = error {
            frame.insert("error".to_owned(), Value::from(error));
        }
        if let Some(id) = id {
            frame.insert("id".to_owned(), id.clone());
        }
        frame.insert("success".to_owned(), Value::Bool(success));
        frame.insert("type".to_owned(), Value::from("response"));
        self.send(&Value::Object(frame));
    }

    /// The agent's encoder is now the version `version` speaks, as `setProtocolVersion` does after it answers.
    fn set_protocol(&self, version: u8) {
        lock(&self.state).protocol = version;
    }

    fn record(&self, entry: &Value) {
        if let Some(log) = &self.config.log {
            append(log, &format!("{entry}\n"));
        }
    }

    /// The agent's `queue_update`: the displayable queues, as they are now.
    fn queue_update(&self) {
        use script::Io as _;
        let (steering, follow_up) = {
            let state = lock(&self.state);
            (state.steering.clone(), state.follow_up.clone())
        };
        self.emit(json!({
            "type": "queue_update",
            "steering": steering,
            "followUp": follow_up,
            "liveSteered": 0,
        }));
    }

    /// One turn's events, as the agent writes them with `messageUpdates: "delta"`: the assistant's text in two deltas, then
    /// a tool call run, then the turn's end and the prompt's result. The prompt's text is echoed in the first delta, so a
    /// test can tell turns apart. The whole turn runs whatever the filter; the filter only drops its events.
    fn turn(&self, id: Option<&Value>, text: &str) {
        use script::Io as _;
        self.emit(json!({ "type": "agent_start" }));
        let n = self.next_message();
        let message_id = format!("msg-{n}");
        let timestamp = stamp(n);
        self.emit(json!({
            "message": { "content": [], "role": "assistant", "timestamp": timestamp },
            "messageId": message_id,
            "type": "message_start",
        }));
        self.emit(update(
            &message_id,
            json!({ "block": { "text": "", "type": "text" }, "contentIndex": 0, "type": "text_start" }),
        ));
        let deltas = [format!("re: {text}"), " done".to_owned()];
        for delta in &deltas {
            self.emit(update(
                &message_id,
                json!({ "contentIndex": 0, "delta": delta, "type": "text_delta" }),
            ));
        }
        let last = json!({
            "content": [{ "text": deltas.concat(), "type": "text" }],
            "role": "assistant",
            "timestamp": timestamp,
        });
        self.emit(json!({ "message": last, "messageId": message_id, "type": "message_end" }));
        self.emit(json!({
            "args": { "command": "true" },
            "toolCallId": "call-1",
            "toolName": "bash",
            "type": "tool_execution_start",
        }));
        self.emit(json!({
            "isError": false,
            "result": {},
            "toolCallId": "call-1",
            "toolName": "bash",
            "type": "tool_execution_end",
        }));
        self.emit(
            json!({ "isTerminal": true, "messages": [], "type": "agent_end", "yielded": true }),
        );
        self.send(&prompt_result(id, "completed"));
        self.emit(json!({ "type": "session_settled" }));
        let next = {
            let mut state = lock(&self.state);
            (!state.follow_up.is_empty()).then(|| state.follow_up.remove(0))
        };
        if let Some(next) = next {
            self.queue_update();
            self.turn(None, &next);
        }
    }
}

/// What an omp launch sets (and removes), as the child saw it: `null` when unset.
fn launch_env(env: &Env) -> Map<String, Value> {
    [
        "PI_CODING_AGENT_DIR",
        "OMP_DAEMON_DIR",
        "OVERLORD_EXE",
        "OVERLORD_KEY",
        "OVERLORD_MAIN",
        "OVERLORD_PROFILE",
        "OVERLORD_TOKEN",
        "OVERLORD_URL",
        "OMPCODE",
        "OMP_PROFILE",
        "TMPDIR",
        "TMP",
        "TEMP",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), json!(env.raw(name))))
    .collect()
}

/// The agent on its arguments, environment and stdin; its exit code.
fn run(
    fake: &Arc<Fake>,
    env: &Env,
    argv: &[String],
    input: UnixStream,
    script: Option<Arc<Script>>,
    withheld_resume_state: &Notify,
) -> i32 {
    // The missing-session exit and the interrupted marker come before the argv is logged. The agent exits 1 before its
    // ready frame when `--resume` names a file that does not exist.
    let resumed = argv
        .iter()
        .position(|a| a == "--resume")
        .and_then(|at| argv.get(at + 1));
    if let Some(resumed) = resumed
        && resumed.starts_with('/')
        && !Path::new(resumed).exists()
    {
        fake.eprint(&format!("Session \"{resumed}\" not found"));
        return 1;
    }
    if let Some(resumed) = resumed
        && fake.config.interrupted
    {
        let exited = json!({
            "id": format!("exited-{}", fake.pid),
            "message": {
                "content": [],
                "errorMessage": "Previous OMP process exited before completing the turn.",
                "role": "assistant",
                "stopReason": "aborted",
            },
            "timestamp": iso(now_ms()),
            "type": "message",
        });
        let digest =
            json!({ "customType": "system-prompt-digest", "data": "fake", "type": "custom" });
        append(Path::new(resumed), &format!("{exited}\n{digest}\n"));
    }
    let arg = |name: &str| {
        argv.windows(2)
            .find(|pair| pair.first().is_some_and(|arg| arg == name))
            .and_then(|pair| pair.get(1))
            .map(String::as_str)
    };
    {
        let mut state = lock(&fake.state);
        if let Some((provider, id)) = env
            .raw("FAKE_AGENT_LAUNCH_MODEL")
            .or_else(|| arg("--model"))
            .and_then(|model| model.split_once('/'))
        {
            state.model = json!({ "id": id, "name": id, "provider": provider });
        }
        if let Some(level) = arg("--thinking") {
            state.set_thinking(level);
        }
    }
    fake.record(
        &json!({ "argv": argv, "overlordSession": env.raw("OVERLORD_SESSION"), "env": launch_env(env) }),
    );
    if let Some(code) = fake.config.exit_on_start {
        fake.eprint(&format!("fake agent: exiting {code} before ready"));
        return code;
    }
    if !fake.config.no_ready {
        let mut ready = json!({
            "maxFrameBytes": 1_048_576,
            "protocolVersion": 1,
            "supportedProtocolVersions": if fake.config.v2 { json!([1, 2]) } else { json!([1]) },
            "type": "ready",
        });
        if fake.config.v2 {
            ready["maxReassembledFrameBytes"] = json!(MAX_REASSEMBLED_BYTES);
        }
        if fake.config.composer_predictions {
            ready["supportsComposerPredictions"] = json!(true);
        }
        if fake.config.owner_review_cache.is_some() {
            ready["ownerReviewReceiptVersion"] = json!(1);
        }
        fake.send(&ready);
    }
    let mut prompted = None;
    if let Some(script) = script {
        match script.on {
            On::Start => {
                let fake = Arc::clone(fake);
                thread::spawn(move || script.play_forever(&*fake));
            }
            On::Prompt => prompted = Some(script),
        }
    }
    let mut input = BufReader::new(input);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match input.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => return 0,
            Ok(_) => {}
        }
        if !fake.gate() {
            return 0;
        }
        let line = String::from_utf8_lossy(&bytes);
        if line.trim().is_empty() {
            continue;
        }
        let Ok(command) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        fake.record(&command);
        if command["type"] == "get_state"
            && resumed.is_some()
            && env.raw("FAKE_AGENT_HANG_STATE_ON_RESUME") == Some("1")
        {
            withheld_resume_state.notify_one();
            continue;
        }
        if command["type"] == "prompt"
            && let Some(message) = command["message"].as_str()
        {
            if fake
                .config
                .exit_prompt
                .as_ref()
                .is_some_and(|p| message.starts_with(p))
            {
                return 3;
            }
            if fake
                .config
                .withhold_prompt
                .as_ref()
                .is_some_and(|p| message.starts_with(p))
            {
                continue;
            }
        }
        handle(fake, prompted.as_ref(), &command);
    }
}

/// One command, as the agent answers it.
fn handle(fake: &Arc<Fake>, prompted: Option<&Arc<Script>>, command: &Value) {
    let id = command.get("id");
    let kind = js_string(command.get("type"));
    let config = &fake.config;
    match kind.as_str() {
        "negotiate_protocol" => {
            let version = command.get("protocolVersion").and_then(Value::as_u64);
            if version != Some(2) || config.refuse_v2 {
                fake.reply(
                    id,
                    &kind,
                    None,
                    Some(format!(
                        "Unsupported RPC protocol version: {}",
                        version.map_or_else(|| "undefined".to_owned(), |v| v.to_string())
                    )),
                );
                return;
            }
            // The response first, its newline out, and only then the encoder: a chunk of the next answer may never
            // reach the host before the answer that negotiated it (omp's `output` does the same).
            fake.reply(id, &kind, Some(json!({ "protocolVersion": 2 })), None);
            fake.set_protocol(2);
        }
        "owner_review" if config.owner_review_cache.is_some() => {
            if command.get("expiresAtMs").and_then(Value::as_u64).is_some() {
                fake.reply(id, &kind, Some(json!({ "runId": command["runId"] })), None);
            } else {
                fake.reply(
                    id,
                    &kind,
                    None,
                    Some("missing native owner review expiry".to_owned()),
                );
            }
        }
        "take_owner_review_receipt" if config.owner_review_cache.is_some() => {
            if fake.drop_review_lookup.swap(false, Ordering::Relaxed) {
                return;
            }
            let receipt = config
                .owner_review_cache
                .as_ref()
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .filter(|value| value["runId"] == command["runId"]);
            fake.reply(id, &kind, Some(json!({ "receipt": receipt })), None);
        }

        "get_entries" => {
            let entries = match config.entries_bytes {
                Some(bytes) => json!([{ "id": "one", "text": "x".repeat(bytes) }]),
                None => json!([]),
            };
            fake.reply(
                id,
                &kind,
                Some(json!({ "entries": entries, "leafId": null })),
                None,
            );
        }
        "get_state" => {
            let state = lock(&fake.state);
            let mut data = json!({
                "hasPendingAsyncWork": false,
                "isSettled": config.settled,
                "isCompacting": config.compacting,
                "contextUsage": config.context,
                "isStreaming": false,
                "sessionFile": state.session,
                "sessionId": "fake",
                "model": state.model,
                "queuedMessages": {
                    "steering": &state.steering,
                    "followUp": &state.follow_up,
                    "liveSteered": 0,
                },
            });
            if let Some(level) = state.effective_thinking() {
                data["thinkingLevel"] = Value::from(level);
            }
            if !config.legacy_thinking
                && let Some(level) = state.thinking.as_deref()
            {
                data["configuredThinkingLevel"] = Value::from(level);
            }
            drop(state);
            fake.reply(id, &kind, Some(data), None);
        }
        "remove_queued_message" => {
            let message = command.get("message").and_then(Value::as_str).unwrap_or("");
            let removed = {
                let mut state = lock(&fake.state);
                let list = match command.get("queue").and_then(Value::as_str) {
                    Some("steering") => Some(&mut state.steering),
                    Some("followUp") => Some(&mut state.follow_up),
                    _ => None,
                };
                list.and_then(|list| {
                    let at = list.iter().position(|text| text == message)?;
                    list.remove(at);
                    Some(())
                })
                .is_some()
            };
            if removed {
                fake.queue_update();
            }
            fake.reply(id, &kind, Some(json!({ "removed": removed })), None);
        }
        "steer" | "follow_up" => {
            let message = js_string(command.get("message"));
            {
                let mut state = lock(&fake.state);
                if kind == "steer" {
                    state.steering.push(message);
                } else {
                    state.follow_up.push(message);
                }
            }
            fake.queue_update();
            fake.reply(id, &kind, Some(json!({})), None);
        }
        "abort_and_prompt" => {
            fake.reply(id, &kind, Some(json!({})), None);
            let message = js_string(command.get("message"));
            fake.turn(None, &message);
        }
        "resume" => {
            let error = match config.resume.as_str() {
                "nothing" => Some("Nothing to resume".to_owned()),
                _ => None,
            };
            fake.reply(id, &kind, Some(json!({})), error);
        }
        "set_event_filter" => {
            let events = command.get("events");
            lock(&fake.state).filter = match events {
                Some(Value::Array(types)) => Some(
                    types
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                ),
                _ => None,
            };
            let data = present(&[
                ("events", events),
                ("messageUpdates", command.get("messageUpdates")),
            ]);
            fake.reply(id, &kind, Some(data), None);
        }
        "prompt" => prompt(fake, prompted, id, command),
        // The cwd a command runs in is what a caller reads; nothing runs.
        "bash" => {
            let cwd = lock(&fake.state).cwd.clone();
            let data = json!({ "exitCode": 0, "output": "", "workingDir": cwd });
            fake.reply(id, &kind, Some(data), None);
        }
        "new_session" => {
            if config.veto_new {
                fake.reply(id, &kind, Some(json!({ "cancelled": true })), None);
                return;
            }
            let mut state = lock(&fake.state);
            state.session = Some(format!(
                "{}.fresh",
                state.session.as_deref().unwrap_or("session")
            ));
            drop(state);
            fake.reply(id, &kind, Some(json!({ "cancelled": false })), None);
        }
        "set_model" => {
            let model_id = js_string(command.get("modelId"));
            let mut state = lock(&fake.state);
            state.model = json!({
                "id": model_id,
                "name": model_id,
                "provider": js_string(command.get("provider")),
            });
            if let Some(level) = command.get("thinkingLevel").and_then(Value::as_str) {
                state.set_thinking(level);
            }
            drop(state);
            let data = present(&[
                ("id", command.get("modelId")),
                ("provider", command.get("provider")),
            ]);
            fake.reply(id, &kind, Some(data), None);
        }
        "set_thinking_level" => {
            lock(&fake.state).set_thinking(&js_string(command.get("level")));
            fake.reply(id, &kind, Some(json!({})), None);
        }
        "get_model_picker" => {
            let state = lock(&fake.state);
            let mut row = state.model.clone();
            if let Some(map) = row.as_object_mut() {
                map.insert("current".to_owned(), Value::Bool(true));
                if let Some(level) = state.effective_thinking() {
                    map.insert("thinkingLevel".to_owned(), Value::from(level));
                }
            }
            drop(state);
            fake.reply(
                id,
                &kind,
                Some(json!({ "recent": 0, "rows": [row], "total": 1 })),
                None,
            );
        }
        "get_available_thinking_levels" => {
            fake.reply(
                id,
                &kind,
                Some(json!({ "levels": ["off", "low", "high"] })),
                None,
            );
        }
        "compact" => fake.reply(id, &kind, Some(json!({ "summary": "s" })), None),
        "navigate_tree" => fake.reply(id, &kind, Some(json!({ "cancelled": false })), None),
        "abort" => fake.reply(id, &kind, None, None),
        // A host's answer to a dialog gets no response frame, as in the agent.
        "extension_ui_response" => {}
        // A child too slow to list its commands: no answer at all.
        "get_available_commands" if config.hang_commands => {}
        "get_available_commands" => {
            let mut commands = vec![json!({ "name": "compact", "source": "builtin" })];
            commands.extend(config.commands.iter().map(|name| {
                let source = if name.starts_with("skill:") {
                    "skill"
                } else {
                    "extension"
                };
                json!({ "name": name, "source": source })
            }));
            fake.reply(id, &kind, Some(json!({ "commands": commands })), None);
        }
        _ => fake.reply(id, &kind, None, Some(format!("unknown command {kind}"))),
    }
}

/// `prompt`: answered `{}`, the dialog raised on the first one, then `/move` and `/new`, a scripted fake on `On::Prompt`
/// plays its next turn, any other prompt the canned turn.
fn prompt(fake: &Arc<Fake>, prompted: Option<&Arc<Script>>, id: Option<&Value>, command: &Value) {
    use script::Io as _;
    fake.reply(id, "prompt", Some(json!({})), None);
    if let Some(dialog) = &fake.config.dialog {
        let first = !std::mem::replace(&mut lock(&fake.state).asked, true);
        if first {
            fake.send(&match dialog.strip_prefix("form:") {
                Some(html) => {
                    json!({ "html": html, "id": "ui-1", "method": "form", "type": "extension_ui_request" })
                }
                None => json!({
                    "id": "ui-1",
                    "message": "Continue?",
                    "method": dialog,
                    "title": "Confirm",
                    "type": "extension_ui_request",
                }),
            });
        }
    }
    // The agent's built-in `/move`: answered as any prompt, moved only into a directory that exists.
    if let Some(dir) = command
        .get("message")
        .and_then(Value::as_str)
        .and_then(|m| m.strip_prefix("/move "))
    {
        let text = if Path::new(dir).is_dir() {
            dir.clone_into(&mut lock(&fake.state).cwd);
            format!("Moved to {dir}.")
        } else {
            format!("Directory does not exist: {dir}")
        };
        fake.send(&json!({ "type": "command_output", "text": text }));
        return;
    }
    if command.get("message").and_then(Value::as_str) == Some("/new") {
        let mut state = lock(&fake.state);
        state.session = Some(format!(
            "{}.new",
            state.session.as_deref().unwrap_or("session")
        ));
        return;
    }
    let id = id.cloned();
    if let Some(script) = prompted {
        let script = Arc::clone(script);
        let player = Arc::clone(fake);
        let next = {
            let mut state = lock(&fake.state);
            let next = state.next_turn;
            state.next_turn = next.wrapping_add(1);
            next
        };
        thread::spawn(move || {
            if let Some(turn) = next
                .checked_rem(script.turns.len())
                .and_then(|i| script.turns.get(i))
            {
                script.play_turn(&*player, turn);
            }
            player.send(&prompt_result(id.as_ref(), "completed"));
            player.emit(json!({ "type": "session_settled" }));
        });
        return;
    }
    let text = match command.get("message") {
        None | Some(Value::Null) => String::new(),
        message => js_string(message),
    };
    fake.turn(id.as_ref(), &text);
}
