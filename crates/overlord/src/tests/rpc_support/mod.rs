//! Shared helpers of the in-process session host tests: a world whose omp is the in-process fake agent
//! ([`FakeProcesses`]), a supervisor on it, and the waits that replace sleeps (the exit hook, `get_state` round trips,
//! an ask sink feeding a channel).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use overlord_core::{Env, Error, FakeClock};
use overlord_testkit::World;
use rustix::process::Signal;
use serde_json::Value;
use tempfile::TempDir;
use tokio::sync::mpsc;

use crate::rpc::supervisor::LogFn;
use crate::rpc::supervisor::process::Processes;
use crate::rpc::supervisor::tmpdir::ROOT_NAME as TMP_ROOT_NAME;
use crate::rpc::{AskSink, Supervisor, SupervisorOptions};
use crate::tests::fake_agent::FakeProcesses;
use crate::tests::fake_agent::script::Script;
use overlord_node_proto::session::{Ask, SpawnSpec};

/// The session the supervisor tests start.
pub const SESSION: &str = "ProbeAgent";
/// Where every fake clock starts (epoch seconds).
pub const T0: f64 = 1_800_000_000.0;
/// The omp the world's `OVERLORD_OMP` names: the one program the fake processes start.
pub const FAKE_OMP: &str = "/fake/bin/omp";

/// A temp dir with the fake's record file and session, the environment that points the fake at them, and the processes
/// that run it.
#[derive(Debug)]
pub struct Fake {
    pub dir: TempDir,
    pub log: PathBuf,
    pub session: PathBuf,
    pub env: Env,
    pub processes: Arc<FakeProcesses>,
}

impl Fake {
    /// A session that has answered once: the agent wrote its (empty) session file in its agent dir (`<dir>/agent`), so
    /// `--resume` of it is accepted and a session host loading it keeps it where it is. Its omp (`OVERLORD_OMP`) and
    /// omp's `OVERLORD_EXE` are the fake agent.
    pub fn new() -> Fake {
        let World { dir, env } = World::new();
        let log = dir.path().join("fake.log");
        let agent = dir.path().join("agent");
        let session = agent.join("sessions/-probe/session.jsonl");
        std::fs::create_dir_all(session.parent().unwrap()).unwrap();
        std::fs::write(&session, "").unwrap();
        let env = env
            .with("OVERLORD_AGENT_DIR", agent.to_string_lossy())
            .with("OVERLORD_EXE_BIN", FAKE_OMP)
            .with("OVERLORD_OMP", FAKE_OMP)
            .with("FAKE_AGENT_LOG", log.to_string_lossy())
            .with("FAKE_AGENT_SESSION", session.to_string_lossy());
        Fake {
            dir,
            log,
            session,
            env,
            processes: FakeProcesses::new(FAKE_OMP),
        }
    }

    /// The same fake with `name` set for every child.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Fake {
        self.env = self.env.with(name, value);
        self
    }

    /// The local picker offers these explicit `provider/id` rows and their exact efforts.
    pub fn with_picker(self, efforts: &Value) -> Fake {
        self.set_picker(efforts);
        let path = self.root().join("picker.json");
        self.with(
            "OVERLORD_MODEL_CATALOG",
            path.to_string_lossy().into_owned(),
        )
    }

    pub fn set_picker(&self, efforts: &Value) {
        std::fs::write(
            self.root().join("picker.json"),
            serde_json::json!({ "efforts": efforts }).to_string(),
        )
        .unwrap();
    }

    /// Every child plays `script`.
    pub fn script(&self, script: &Script) {
        self.processes.play(script.clone());
    }

    /// A release file path in the dir (not created).
    pub fn release(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The temp dir.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// The session file's path as the fake reports it.
    pub fn session_text(&self) -> String {
        self.session.to_string_lossy().into_owned()
    }

    /// `kill(pid, signal)` on a fake child.
    pub fn kill(&self, pid: u32, signal: Signal) {
        assert!(
            self.processes.signal(pid, signal),
            "no fake child has pid {pid}"
        );
    }
}

/// The supervisor tests' spec: `ProbeSession` in the dir, label `probe`, model `m1`.
pub fn spec(fake: &Fake) -> SpawnSpec {
    let mut spec = SpawnSpec::blank(SESSION);
    spec.cwd = Some(fake.root().to_string_lossy().into_owned());
    spec.label = Some("probe".to_owned());
    spec.model = Some("m1".to_owned());
    spec
}

/// Every line the fake recorded: its argv frames and the commands it was asked.
pub fn recorded(fake: &Fake) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(&fake.log) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The argv of every child the fake ran.
pub fn argvs(fake: &Fake) -> Vec<Vec<String>> {
    recorded(fake)
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry.get("argv")?.clone()).ok())
        .collect()
}

/// The `set_event_filter` commands the fake received, in order, each as `{events, messageUpdates}` (present keys).
pub fn filters(fake: &Fake) -> Vec<Value> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "set_event_filter")
        .map(|e| {
            let mut kept = serde_json::Map::new();
            for key in ["events", "messageUpdates"] {
                if let Some(value) = e.get(key) {
                    kept.insert(key.to_owned(), value.clone());
                }
            }
            Value::Object(kept)
        })
        .collect()
}

/// A `LogFn` collecting the supervisor's lines.
#[derive(Debug, Clone, Default)]
pub struct Logs {
    pub lines: Arc<Mutex<Vec<String>>>,
}

impl Logs {
    /// The sink.
    pub fn log_fn(&self) -> LogFn {
        let lines = Arc::clone(&self.lines);
        Arc::new(move |line: &str| lines.lock().unwrap().push(line.to_owned()))
    }

    /// Every line so far.
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    /// True when a line equals `line`.
    pub fn has(&self, line: &str) -> bool {
        self.lines().iter().any(|l| l == line)
    }

    /// Yields until a line equals `line`; the lines so far when it never comes.
    pub async fn until(&self, line: &str) {
        for _ in 0..2000 {
            if self.has(line) {
                return;
            }
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        panic!("the log never said {line:?}: {:?}", self.lines());
    }
}

/// The `on_exit` hook as a channel: each exit, in order.
#[derive(Debug)]
pub struct Exits {
    tx: mpsc::UnboundedSender<String>,
    rx: mpsc::UnboundedReceiver<String>,
}

impl Exits {
    pub fn new() -> Exits {
        let (tx, rx) = mpsc::unbounded_channel();
        Exits { tx, rx }
    }

    /// The hook to install.
    pub fn hook(&self) -> LogFn {
        let tx = self.tx.clone();
        Arc::new(move |session: &str| {
            let _ = tx.send(session.to_owned());
        })
    }

    /// The next exit's session, once its state is decided.
    pub async fn next(&mut self) -> String {
        self.rx.recv().await.unwrap()
    }
}

/// A supervisor running the fake agent on the fake's environment and `clock`; `extra` adjusts the options last.
pub fn supervisor(
    fake: &Fake,
    clock: &FakeClock,
    extra: impl FnOnce(&mut SupervisorOptions),
) -> (Supervisor, Logs, Exits) {
    let logs = Logs::default();
    let exits = Exits::new();
    let processes: Arc<dyn Processes> = fake.processes.clone();
    let mut options = SupervisorOptions {
        env: fake.env.clone(),
        clock: Arc::new(clock.clone()),
        store: None,
        asks: None,
        log: logs.log_fn(),
        processes,
        irc: None,
        on_exit: Some(exits.hook()),
        access: None,
        tmp_root: Some(fake.root().join("state").join(TMP_ROOT_NAME)),
        records: None,
        compact_timeout: std::time::Duration::from_secs(
            crate::config::daemon::COMPACT_TIMEOUT_DEFAULT.unsigned_abs(),
        ),
        events: None,
        hibernate_after: None,
    };
    extra(&mut options);
    (Supervisor::new(options), logs, exits)
}

/// A child's argv from `--mode` on: Overlord's own flags, after omp's (`--config`, the `-e` pairs).
pub fn from_mode(argv: &[String]) -> &[String] {
    let at = argv.iter().position(|a| a == "--mode").unwrap();
    &argv[at..]
}

/// The first line the fake recorded that `pred` accepts: what the child writes after an answer is in once a later
/// `get_state` round trip is (the child answers in order and records every line first).
pub async fn until_logged(
    sup: &Supervisor,
    session: &str,
    fake: &Fake,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..200 {
        if let Some(found) = recorded(fake).into_iter().find(|e| pred(e)) {
            return found;
        }
        let _ = sup.status(session).await;
        tokio::task::yield_now().await;
    }
    panic!("the fake never recorded it: {:?}", recorded(fake));
}

/// What a test's ask sink answers a raised form.
#[derive(Debug, Clone)]
pub enum AskAnswer {
    /// Kept until answered.
    Keep,
    /// Refused: the child is steered with this text.
    Refuse(String),
    /// The sink fails (`db locked`).
    Fail(String),
}

/// An ask sink feeding the raised forms into a channel and recording every `gone`.
#[derive(Debug)]
pub struct Asks {
    answer: AskAnswer,
    raised: mpsc::UnboundedSender<Ask>,
    pub gone: Mutex<Vec<Option<(String, u32)>>>,
    pub withdrawn: Mutex<Vec<(String, u32, String)>>,
}

impl Asks {
    /// The sink and the forms it receives.
    pub fn new(answer: AskAnswer) -> (Arc<Asks>, mpsc::UnboundedReceiver<Ask>) {
        let (raised, rx) = mpsc::unbounded_channel();
        let asks = Arc::new(Asks {
            answer,
            raised,
            gone: Mutex::new(Vec::new()),
            withdrawn: Mutex::new(Vec::new()),
        });
        (asks, rx)
    }
}

impl AskSink for Asks {
    fn raised(&self, ask: &Ask) -> Result<Option<String>, Error> {
        let _ = self.raised.send(ask.clone());
        match &self.answer {
            AskAnswer::Keep => Ok(None),
            AskAnswer::Refuse(text) => Ok(Some(text.clone())),
            AskAnswer::Fail(why) => Err(Error::internal(why)),
        }
    }

    fn withdrawn(&self, session: &str, pid: u32, request: &str) {
        self.withdrawn
            .lock()
            .unwrap()
            .push((session.to_owned(), pid, request.to_owned()));
    }

    fn gone(&self, child: Option<(&str, u32)>) {
        self.gone
            .lock()
            .unwrap()
            .push(child.map(|(session, pid)| (session.to_owned(), pid)));
    }
}

/// Yields until more than `count` sleeps wait on `clock`.
pub async fn sleepers_above(clock: &FakeClock, count: usize) {
    while clock.sleepers() <= count {
        tokio::task::yield_now().await;
    }
}
