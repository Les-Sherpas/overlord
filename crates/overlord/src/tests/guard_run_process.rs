//! `overlord guard run-process` and `guard process-queueing`: the JSON-line protocol the `run_process` tool reads, at
//! once with no overlordd heartbeat, queued behind a fresh one until admitted, and aborted with its request removed.
//! The queue is overlordd's: the runner reaches it through a verb server over the world, as the workspace's main
//! session `Q`. The world's clock is frozen at `$OVERLORD_NOW`: a heartbeat written at that instant is fresh, and a
//! queued request never times out on its own.

use crate::tests::verb_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use overlord_core::exec::Abort;
use overlord_core::{Env, Error, clock_from_env};
use overlord_testkit::World;
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use verb_support::{Cli, VerbServer};

use crate::cli::guard::run_process_request;

const NOW: &str = "1764000000";
const ID: &str = "0b6c2f3e-1d2a-4c5b-9e8f-7a6b5c4d3e2f.r1";
const KEY: &str = "/test/queue";
const TEST_DEADLINE: Duration = Duration::from_secs(10);

/// A world whose workspace `KEY` has the main session `Q`, the session each session runs as.
fn world() -> World {
    let mut world = World::new();
    world.env = world.env.clone().with("OVERLORD_NOW", NOW);
    let out = Cli::new(&world)
        .args(["init", "--project", KEY, "--main", "Q"])
        .env_remove("OVERLORD_SESSION")
        .run();
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    world.env = world
        .env
        .clone()
        .with("OVERLORD_SESSION", "Q")
        .with("OVERLORD_KEY", KEY);
    world
}

fn processes(world: &World) -> PathBuf {
    world.state_dir().join("processes")
}

/// overlordd's heartbeat at the frozen instant: the queue on.
fn fresh_heartbeat(world: &World) {
    let dir = processes(world);
    std::fs::create_dir_all(&dir).unwrap();
    let at: f64 = NOW.parse::<f64>().unwrap() * 1000.0;
    std::fs::write(
        dir.join("daemon.json"),
        json!({ "agents": 1, "at": at, "enabled": true }).to_string(),
    )
    .unwrap();
}

/// `guard run-process` for `Q` over a verb server on the world, run on a runtime of its own.
struct Runner {
    env: Env,
    base: PathBuf,
    runtime: Runtime,
    _server: VerbServer,
}

/// One run in flight: its task, and the lines it emitted so far.
struct Running {
    task: JoinHandle<Result<(), Error>>,
    lines: Arc<Mutex<Vec<Value>>>,
    abort: Abort,
}

impl Runner {
    fn new(world: &World) -> Runner {
        let server = VerbServer::start(&world.env);
        let token = server.token(Some("Q"), Some(KEY));
        Runner {
            env: world
                .env
                .clone()
                .with("OVERLORD_URL", &server.url)
                .with("OVERLORD_TOKEN", token),
            base: world.root().to_path_buf(),
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
            _server: server,
        }
    }

    fn start(&self, request: &Value) -> Running {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let abort = Abort::new();
        let (env, base, request) = (self.env.clone(), self.base.clone(), request.clone());
        let (sink, stop) = (Arc::clone(&lines), abort.clone());
        let clock = clock_from_env(&env).unwrap();
        let task = self.runtime.spawn(async move {
            let emit = move |line: &Value| sink.lock().unwrap().push(line.clone());
            let request = request.as_object().unwrap();
            run_process_request(&env, clock, request, &base, &stop, &emit).await
        });
        Running { task, lines, abort }
    }

    /// The run's result and every line it emitted (`run-process` emits one per report, then the answer).
    fn finish(&self, running: Running) -> (Result<(), Error>, Vec<Value>) {
        let result = self
            .runtime
            .block_on(async {
                tokio::time::timeout(TEST_DEADLINE, running.task)
                    .await
                    .expect("guard runner did not settle")
            })
            .unwrap();
        let lines = running.lines.lock().unwrap().clone();
        (result, lines)
    }

    fn run(&self, request: &Value) -> (Result<(), Error>, Vec<Value>) {
        self.finish(self.start(request))
    }
}

/// Blocks until the runner has queued its request (it writes the file before it waits for an admit).
fn wait_for_request(dir: &Path) {
    let file = dir.join(format!("{ID}.request.json"));
    let deadline = Instant::now() + TEST_DEADLINE;
    while !file.exists() {
        assert!(Instant::now() < deadline, "guard runner did not enqueue");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "admission.lock")
        .collect();
    names.sort();
    names
}

#[test]
fn a_request_with_no_valid_id_is_refused() {
    let world = world();
    let (result, lines) = Runner::new(&world).run(&json!({ "id": "bad id", "command": "echo hi" }));
    assert_eq!(
        result.unwrap_err().message(),
        "guard run-process: the request names no valid id"
    );
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn process_queueing_reads_the_heartbeat_on_the_frozen_clock() {
    let world = world();
    let queueing = || {
        let out = Cli::new(&world).args(["guard", "process-queueing"]).run();
        assert_eq!(out.code, 0, "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(queueing(), json!({ "queueing": false }));
    fresh_heartbeat(&world);
    assert_eq!(queueing(), json!({ "queueing": true }));
}

#[test]
fn an_abort_cancels_a_queued_request_with_an_answer_and_removes_its_files() {
    let world = world();
    fresh_heartbeat(&world);
    let dir = processes(&world);
    let runner = Runner::new(&world);
    let running = runner.start(&json!({ "id": ID, "command": "sleep 30" }));
    wait_for_request(&dir);
    running.abort.abort();
    let (result, lines) = runner.finish(running);
    result.unwrap();
    assert_eq!(
        lines.last().unwrap(),
        &json!({ "text": "cancelled before admission", "is_error": true })
    );
    assert_eq!(names_in(&dir), ["daemon.json"]);
}

#[test]
fn the_remote_runner_claims_dispatch_if_the_queue_turns_off() {
    use crate::processes::files::{Heartbeat, write_heartbeat};

    let world = world();
    fresh_heartbeat(&world);
    let dir = processes(&world);
    let runner = Runner::new(&world);
    let running = runner.start(&json!({ "id": ID, "command": "echo claimed" }));
    wait_for_request(&dir);
    assert_eq!(recorded_request(&world)["claim_dispatch"], true);
    write_heartbeat(
        &dir,
        &Heartbeat {
            enabled: false,
            sessions: 1.0,
            at_ms: NOW.parse::<f64>().unwrap() * 1000.0,
            host: crate::processes::measure::HostLoad::Unsampled,
        },
    )
    .unwrap();
    let (result, lines) = runner.finish(running);
    result.unwrap();
    assert_eq!(
        lines.last().unwrap(),
        &json!({ "text": "claimed\nexit code: 0", "is_error": false })
    );
    assert_eq!(names_in(&dir), ["daemon.json"]);
}

/// `overlord <args>` as `agent` of the workspace: its exit code and its JSON answer.
fn as_session(world: &World, session: &str, args: &[&str]) -> (i32, Value) {
    let out = Cli::new(world)
        .args(args)
        .env("OVERLORD_SESSION", session)
        .run();
    (
        out.code,
        serde_json::from_str(&out.stdout).unwrap_or(Value::Null),
    )
}

/// Ann, a second session of the workspace.
fn add_ann(world: &World) {
    let db = overlord_db::Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    crate::store::sessions::add_worker(
        &db,
        KEY,
        crate::store::sessions::NewSession {
            name: "Ann",
            ..crate::store::sessions::NewSession::default()
        },
        1.0,
    )
    .unwrap();
}

#[test]
fn a_request_is_its_sessions_alone_to_queue_again_read_or_mark() {
    let world = world();
    add_ann(&world);
    let queue = |session: &str| {
        as_session(
            &world,
            session,
            &[
                "guard",
                "queue-request",
                "--project",
                KEY,
                "--id",
                ID,
                "--command",
                "true",
                "--cwd",
                "/",
                "--pid",
                "1",
            ],
        )
    };
    assert_eq!(queue("Q").0, 0);
    let not_yours = json!({ "error": format!("request {ID} is not yours (Ann)") });
    assert_eq!(queue("Ann"), (1, not_yours.clone()));
    let state = ["guard", "queue-state", "--project", KEY, "--id", ID];
    assert_eq!(as_session(&world, "Ann", &state), (1, not_yours.clone()));
    let cancel = [
        "guard",
        "queue-mark",
        "--project",
        KEY,
        "--id",
        ID,
        "--cancel",
    ];
    assert_eq!(as_session(&world, "Ann", &cancel), (1, not_yours));
    // A request goes in the caller's own workspace only.
    let (code, elsewhere) = as_session(
        &world,
        "Q",
        &[
            "guard",
            "queue-request",
            "--project",
            "/elsewhere",
            "--id",
            ID,
            "--command",
            "true",
            "--cwd",
            "/",
            "--pid",
            "1",
            "--service",
        ],
    );
    assert_eq!(code, 1, "{elsewhere}");
    // Q's request is still Q's, and uncancelled.
    let (code, ours) = as_session(&world, "Q", &state);
    assert_eq!((code, &ours["cancelled"]), (0, &json!(false)), "{ours}");
}

/// `guard queue-request` for `Q` with `--id ID --command true --cwd /` and `extra`.
fn queue_request(world: &World, extra: &[&str]) -> (i32, Value) {
    let mut args = vec![
        "guard",
        "queue-request",
        "--project",
        KEY,
        "--id",
        ID,
        "--command",
        "true",
        "--cwd",
        "/",
    ];
    args.extend_from_slice(extra);
    as_session(world, "Q", &args)
}

/// The request file overlordd holds for `ID`.
fn recorded_request(world: &World) -> Value {
    let text =
        std::fs::read_to_string(processes(world).join(format!("{ID}.request.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_request_records_its_port_and_refuses_a_pid_or_port_out_of_range() {
    let world = world();
    assert_eq!(
        queue_request(&world, &["--pid", "-1"]),
        (1, json!({ "error": "--pid is not a process id" }))
    );
    assert_eq!(
        queue_request(&world, &["--pid", "1", "--port", "70000"]),
        (1, json!({ "error": "--port is not a port" }))
    );
    assert_eq!(
        queue_request(&world, &["--pid", "1", "--port", "8080"]),
        (0, json!({ "ok": true }))
    );
    let request = recorded_request(&world);
    assert_eq!(
        (&request["port"], &request["ticket"]),
        (&json!(8080), &Value::Null)
    );
}

/// Not a refusal: the failed write is reported on stderr, and nothing answers `ok`.
#[test]
fn a_request_overlordd_cannot_write_is_an_error_never_an_ok() {
    let world = world();
    std::fs::write(processes(&world), "not a directory").unwrap();
    let out = Cli::new(&world)
        .args([
            "guard",
            "queue-request",
            "--project",
            KEY,
            "--id",
            ID,
            "--command",
            "true",
            "--cwd",
            "/",
            "--pid",
            "1",
        ])
        .run();
    let stderr = &out.stderr;
    assert_eq!(out.code, 1, "{stderr}");
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(
        stderr.contains(&format!("request {ID} could not be recorded")),
        "{stderr}"
    );
}
