//! Watcher ticks against fake Mimic HTTP and OMP stdio peers, with a temporary DB and session file.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::log_support::capture;
use super::slot_support::{ReadySlot, ready_slot};
use crate::config::settings::{Writer, set_setting};
use crate::config::stored::{WATCHERS_ENABLED, WATCHERS_MODEL, WATCHERS_MODEL_DEFAULT};
use crate::daemon::Loop as _;
use crate::rpc::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::store::sessions::set_session_file;
use crate::store::stored::{store_value, store_value_with_choice};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::watcher::call::Transport;
use crate::watcher::loop_::{OpenDb, WatcherLoop};
use crate::watcher::run::{self, WatcherDeps};
use crate::watcher::store::{self, FIRST_DELAY};
use overlord_core::http::Reply;
use overlord_core::{Env, FakeClock};
use overlord_db::Db;
use serde_json::{Value, json};
use tempfile::TempDir;

const KEY: &str = "/test/workspace";
const SESSION: &str = "Agent A";
const SLUG: &str = "ticket";
const T0: f64 = 1_800_000_000.0;
/// When the ticket was created: 2026-12-01T00:00:00Z, before the turns the tests append.
const CREATED: f64 = 1_796_083_200.0;
/// Mimic's address (`mimic.url`) and key (`<state>/mimic-key`).
const MIMIC_URL: &str = "http://127.0.0.1:8787";
const MIMIC_KEY: &str = "sk-local-test";

/// The network's side: every model request (`{method, url, headers, body}`, the body parsed) and the queued model
/// answers (a valid one when the queue is empty).
#[derive(Debug, Default)]
struct Gateway {
    requests: Mutex<Vec<Value>>,
    answers: Mutex<VecDeque<Value>>,
}

impl Gateway {
    fn answer(&self, answer: Value) {
        self.answers.lock().unwrap().push_back(answer);
    }

    fn prompts(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| {
                request["body"]["messages"][0]["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }
}

/// One state the model answers, as the tool's input.
fn input(summary: &str, progress: f64) -> Value {
    json!({
        "updated_at": "1999-01-01T00:00:00Z",
        "summary": summary,
        "progress": progress,
        "remaining": "the review and the merge",
        "remaining_minutes": 30,
        "confidence": {"value": 0.8, "reason": "The turns read cleanly."},
    })
}

/// A Messages reply carrying `input` as the `ticket_state` call.
fn answer(state: &Value) -> Value {
    json!({
        "content": [{"type": "tool_use", "name": "ticket_state", "input": state.clone()}],
        "stop_reason": "tool_use",
    })
}

impl Transport for Gateway {
    fn send<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        body: Option<String>,
        _timeout: Duration,
    ) -> BoxFuture<'a, Reply> {
        let headers: serde_json::Map<String, Value> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Value::from(*value)))
            .collect();
        let seen = json!({
            "method": method,
            "url": url,
            "headers": headers,
            "body": body.as_deref().map_or(Value::Null, |b| serde_json::from_str(b).unwrap()),
        });
        self.requests.lock().unwrap().push(seen);
        let reply = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| answer(&input("Built the watchers.", 0.5)));
        Box::pin(std::future::ready(Ok(Reply {
            status: 200,
            retry_after: None,
            body: reply.to_string(),
        })))
    }
}

/// One workspace, one session and its open ticket, one session file; the state dir holds the db; `mimic.url` and the
/// key are Mimic's.
struct World {
    dir: TempDir,
    env: Env,
    db: Db,
    session: PathBuf,
}

impl World {
    /// A world whose Mimic is `MIMIC_URL` with `MIMIC_KEY`: `mimic.url` in `overlordd.json`, the key in `<state>/mimic-key`.
    fn new() -> World {
        let world = World::unconfigured();
        let root = world.dir.path();
        std::fs::write(
            root.join("overlordd.json"),
            json!({"OVERLORD_MIMIC_URL": MIMIC_URL}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("mimic-key"), format!("{MIMIC_KEY}\n")).unwrap();
        world
    }

    /// A world with no Mimic.
    fn unconfigured() -> World {
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_str().unwrap();
        let env = Env::empty()
            .with("HOME", root)
            .with("TMPDIR", root)
            .with("OVERLORD_STATE_DIR", root)
            .with(
                "OVERLORD_DAEMON_CONFIG",
                dir.path().join("overlordd.json").to_string_lossy(),
            )
            .with("OVERLORD_UNDER_TEST", "1");
        let db = Db::open(&overlord_db::path_in(dir.path()), &env).unwrap();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p0"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        crate::store::stored::store_value(&db, KEY, "merge.auto-merge", "yes", T0).unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
                rusqlite::params![KEY, SESSION, T0],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                rusqlite::params![KEY, SLUG, SESSION, CREATED],
            )
            .unwrap();
        let session = dir.path().join("session.jsonl");
        std::fs::write(&session, "").unwrap();
        set_session_file(&db, KEY, SESSION, session.to_str()).unwrap();
        store::ensure_open(&db, T0).unwrap();
        World {
            dir,
            env,
            db,
            session,
        }
    }

    fn native() -> World {
        use std::os::unix::fs::PermissionsExt as _;

        let mut world = Self::unconfigured();
        let executable = world.dir.path().join("omp");
        std::fs::write(
            &executable,
            r#"#!/bin/sh
set -eu
[ "$#" = 3 ] && [ "$1" = auth-gateway ] && [ "$2" = stdio ] && [ "$3" = --exact-model ] || exit 3
IFS= read -r frame
printf '%s\n' "$frame" > "$HOME/request.json"
printf '%s\n' '{"ready":true}'
if [ -f "$HOME/stderr.txt" ]; then /bin/cat "$HOME/stderr.txt" >&2; fi
exec /bin/cat "$HOME/reply.json"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        world.env = world.env.with("OVERLORD_OMP", executable.to_string_lossy());
        world
    }

    fn with_picker(mut self, efforts: &Value) -> Self {
        self.picker_efforts(efforts);
        self.env = self.env.with(
            crate::catalog::CATALOG_ENV,
            self.dir.path().join("picker.json").to_string_lossy(),
        );
        self
    }

    fn picker_efforts(&self, efforts: &Value) {
        std::fs::write(
            self.dir.path().join("picker.json"),
            json!({"efforts": efforts}).to_string(),
        )
        .unwrap();
    }

    fn native_reply(&self, status: u16, body: &Value) {
        let reply = json!({"id": 1, "status": status, "body": body});
        std::fs::write(self.dir.path().join("reply.json"), reply.to_string()).unwrap();
    }

    fn append(&self, id: &str, role: &str, text: &str, at: &str) {
        append_to(&self.session, id, role, text, at);
    }

    /// One tick on its own db handle, as the daemon runs it.
    async fn tick(&self, deps: &WatcherDeps, now: f64) {
        let db = Db::open(&overlord_db::path_in(self.dir.path()), &self.env).unwrap();
        run::tick(db, KEY, SLUG, deps, now).await.unwrap();
    }

    fn deps(&self, gateway: &Arc<Gateway>) -> WatcherDeps {
        WatcherDeps {
            http: gateway.clone(),
            env: self.env.clone(),
            jitter: Arc::new(|| 0.0),
        }
    }

    fn state(&self) -> Option<Value> {
        store::row(&self.db, KEY, SLUG)
            .unwrap()
            .unwrap()
            .state
            .map(|text| serde_json::from_str(&text).unwrap())
    }

    fn row(&self) -> store::WatcherRow {
        store::row(&self.db, KEY, SLUG).unwrap().unwrap()
    }
}

/// Append one message entry to the session file at `path`.
fn append_to(path: &std::path::Path, id: &str, role: &str, text: &str, at: &str) {
    use std::io::Write as _;
    let line = json!({
        "type": "message",
        "id": id,
        "timestamp": at,
        "message": {"role": role, "content": [{"type": "text", "text": text}]},
    });
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

#[tokio::test]
async fn a_new_state_is_written_and_the_cursor_moves() {
    let world = World::new();
    world.append("m1", "user", "Do the thing.", "2026-12-01T12:00:00Z");
    world.append("m2", "assistant", "On it.", "2026-12-01T12:00:01Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let state = world.state().unwrap();
    assert_eq!(state["summary"], "Built the watchers.");
    let row = world.row();
    assert!(row.cursor.is_some());
    assert!(row.cursor.as_deref().unwrap().contains("\"offset\""));
    assert_eq!(row.last_ok_ts, Some(T0 + 10.0));
    assert_eq!(row.next_run_ts, Some(T0 + 40.0));
    let prompt = &gateway.prompts()[0];
    assert!(prompt.contains("Do the thing."), "{prompt}");
    assert!(prompt.contains("{}"), "first state is `{{}}`");
}

#[tokio::test]
async fn the_watcher_calls_mimic_with_its_bearer_key_and_the_strict_tool() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let requests = gateway.requests.lock().unwrap();
    assert_eq!(requests.len(), 1, "one call");
    let request = &requests[0];
    assert_eq!(request["method"], "POST");
    assert_eq!(request["url"], format!("{MIMIC_URL}/v1/messages"));
    assert_eq!(
        request["headers"]["authorization"],
        format!("Bearer {MIMIC_KEY}")
    );
    assert_eq!(request["headers"]["anthropic-version"], "2023-06-01");
    assert_eq!(request["headers"]["content-type"], "application/json");
    assert_eq!(
        request["headers"].as_object().unwrap().len(),
        3,
        "no other header"
    );
    let body = &request["body"];
    assert!(body.get("stream").is_none(), "a plain call");
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["output_config"], json!({"effort": "low"}));
    assert_eq!(body["tools"][0]["name"], "ticket_state");
    assert_eq!(body["tools"][0]["strict"], true);
    assert_eq!(
        body["tools"][0]["input_schema"]["properties"]["confidence"]["additionalProperties"],
        false
    );
    assert_eq!(body["tool_choice"], json!({"type": "auto"}));
    assert_eq!(body["max_tokens"], 4096);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1, "one message");
    assert_eq!(body["messages"][0]["role"], "user");
    let prompt = body["messages"][0]["content"].as_str().unwrap();
    assert!(prompt.contains("Start."), "the prompt, as text: {prompt}");
    let keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "model",
            "max_tokens",
            "messages",
            "tools",
            "tool_choice",
            "output_config"
        ],
        "nothing else, in the Messages request's order"
    );
    drop(requests);
    assert_eq!(
        world.row().model.as_deref(),
        Some("mimic/claude-sonnet-5-5:low")
    );
}

#[tokio::test]
async fn a_mimic_tier_row_calls_its_model() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    store_value(&world.db, KEY, WATCHERS_MODEL, "mimic/auto-eco", T0).unwrap();
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(
        gateway.requests.lock().unwrap()[0]["body"]["model"],
        "auto-eco"
    );
}

#[tokio::test]
async fn an_unset_mimic_is_a_recorded_failure_naming_the_settings() {
    let world = World::unconfigured();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert!(gateway.requests.lock().unwrap().is_empty(), "no call");
    assert_eq!(world.state(), None);
    let row = world.row();
    let error = row.error.unwrap();
    assert!(
        error.contains("Mimic is not set up") && error.contains("mimic.url"),
        "{error}"
    );
    assert_eq!(row.failures, 1);
}

#[tokio::test]
async fn a_confidence_written_as_a_string_is_still_rejected() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    let mut state = input("Working.", 0.5);
    state["confidence"] = json!("\n<parameter name=\"value\">0.7");
    gateway.answer(answer(&state));
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(world.state(), None);
    let row = world.row();
    assert!(row.error.is_some(), "the failure is visible");
    assert_eq!(row.failures, 1);
}

const CODEX: &str = "openai-codex/gpt-6.1-terra";
const CODEX_HIGH: &str = "openai-codex/gpt-6.1-terra:high";

fn native_answer(model: &str, output: &Value) -> Value {
    json!({"model": model, "status": "completed", "output": output})
}

fn native_tool(name: &str, state: &Value) -> Value {
    json!({"type": "function_call", "name": name, "arguments": state.to_string()})
}

#[tokio::test]
async fn saves_and_runs_the_selected_native_provider() {
    let world = World::native();
    let gateway = Arc::new(Gateway::default());
    set_setting(
        &world.db,
        &world.env,
        KEY,
        WATCHERS_MODEL,
        CODEX_HIGH,
        T0,
        &Writer::default(),
    )
    .unwrap();
    world.append(
        "m1",
        "user",
        "Start the synthetic ticket.",
        "2026-12-01T12:00:00Z",
    );
    world.native_reply(
        200,
        &native_answer(
            CODEX,
            &json!([native_tool(
                "ticket_state",
                &input("Native model updated the ticket.", 0.3)
            )]),
        ),
    );
    world.tick(&world.deps(&gateway), T0 + 10.0).await;

    let request: Value =
        serde_json::from_slice(&std::fs::read(world.dir.path().join("request.json")).unwrap())
            .unwrap();
    assert_eq!(request["path"], "/v1/responses");
    let body = &request["body"];
    assert_eq!(body["model"], CODEX_HIGH);
    assert_eq!(body["max_output_tokens"], 4096);
    assert_eq!(body["tool_choice"], "auto");
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert_eq!(body["tools"][0]["name"], "ticket_state");
    assert_eq!(body["tools"][0]["strict"], true);
    assert_eq!(
        body["tools"][0]["parameters"]["additionalProperties"],
        false
    );
    assert!(
        body["input"]
            .as_str()
            .unwrap()
            .contains("Start the synthetic ticket.")
    );
    let row = world.row();
    assert_eq!(row.error, None);
    assert_eq!(row.model.as_deref(), Some(CODEX_HIGH));
    assert!(row.cursor.is_some());
    assert_eq!(
        world.state().unwrap()["summary"],
        "Native model updated the ticket."
    );
    assert!(gateway.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stale_recorded_effort_does_not_run_either_watcher_route() {
    for (world, model) in [
        (World::native(), CODEX),
        (World::new(), "mimic/vendor/model"),
    ] {
        let world = world.with_picker(&json!({(model): ["high"]}));
        let gateway = Arc::new(Gateway::default());
        let deps = world.deps(&gateway);
        let choice = SessionModel {
            model: model.to_owned(),
            thinking: Some("high".to_owned()),
        };
        let selector = choice.label();
        store_value_with_choice(&world.db, KEY, WATCHERS_MODEL, &selector, T0, Some(&choice))
            .unwrap();

        world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
        let tools = json!([native_tool("ticket_state", &input("Started.", 0.3))]);
        let request_path = world.dir.path().join("request.json");
        if model == CODEX {
            world.native_reply(200, &native_answer(model, &tools));
        }
        world.tick(&deps, T0 + 10.0).await;
        let before = world.row();
        assert_eq!(before.error, None, "{model}");
        assert_eq!(before.model.as_deref(), Some(selector.as_str()));
        assert!(before.state.is_some());
        assert!(before.cursor.is_some());
        if model == CODEX {
            std::fs::remove_file(&request_path).unwrap();
            world.native_reply(200, &native_answer(&selector, &tools));
        }
        let http_calls = gateway.requests.lock().unwrap().len();

        // The original model and effort are both still offered, but OMP would now
        // interpret the same selector as a different, literal model.
        world.picker_efforts(&json!({(model): ["high"], (selector.as_str()): []}));
        world.append("m2", "assistant", "Still working.", "2026-12-01T12:00:01Z");
        world.tick(&deps, T0 + 40.0).await;

        assert!(!request_path.exists(), "{model}: no native inference");
        assert_eq!(gateway.requests.lock().unwrap().len(), http_calls);
        let after = world.row();
        assert_eq!(after.state, before.state);
        assert_eq!(after.session_file, before.session_file);
        assert_eq!(after.cursor, before.cursor);
        assert_eq!(after.model, before.model);
        assert_eq!(after.last_ok_ts, before.last_ok_ts);
        assert_eq!(after.failures, 1, "{model}");
        assert_eq!(after.next_run_ts, Some(T0 + 100.0));
        let error = after.error.unwrap();
        assert!(
            error.contains(WATCHERS_MODEL) && error.contains(selector.as_str()),
            "{error}"
        );
    }
}

#[tokio::test]
async fn the_mimic_messages_route_does_not_turn_a_recorded_literal_id_into_effort() {
    const MODEL: &str = "mimic/vendor/model:high";
    let world = World::new().with_picker(&json!({(MODEL): []}));
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    let choice = SessionModel {
        model: MODEL.to_owned(),
        thinking: None,
    };
    store_value_with_choice(&world.db, KEY, WATCHERS_MODEL, MODEL, T0, Some(&choice)).unwrap();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");

    world.tick(&deps, T0 + 10.0).await;
    let refused = world.row();
    assert!(gateway.requests.lock().unwrap().is_empty());
    assert!(refused.error.unwrap().contains("literal colon model ID"));
    assert_eq!(refused.state, None);
    assert_eq!(refused.cursor, None);

    // Updating via the legacy interface clears the witness. The same label
    // resumes its original meaning and still runs without reading a picker.
    std::fs::remove_file(world.dir.path().join("picker.json")).unwrap();
    store_value(&world.db, KEY, WATCHERS_MODEL, MODEL, T0 + 20.0).unwrap();
    world.tick(&deps, T0 + 70.0).await;
    let requests = gateway.requests.lock().unwrap();
    assert_eq!(requests[0]["body"]["model"], "vendor/model");
    assert_eq!(requests[0]["body"]["output_config"]["effort"], "high");
    assert!(world.state().is_some());
}

#[tokio::test]
async fn native_reply_does_not_strip_a_recorded_literal_model_suffix() {
    const MODEL: &str = "openrouter/vendor/model:high";
    let world = World::native().with_picker(&json!({(MODEL): []}));
    let gateway = Arc::new(Gateway::default());
    let choice = SessionModel {
        model: MODEL.to_owned(),
        thinking: None,
    };
    store_value_with_choice(&world.db, KEY, WATCHERS_MODEL, MODEL, T0, Some(&choice)).unwrap();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let tools = json!([native_tool(
        "ticket_state",
        &input("Wrong native model.", 0.3)
    )]);
    world.native_reply(200, &native_answer("openrouter/vendor/model", &tools));

    world.tick(&world.deps(&gateway), T0 + 10.0).await;

    let row = world.row();
    assert!(row.error.unwrap().contains("different model"));
    assert_eq!(row.state, None);
    assert_eq!(row.cursor, None);
    assert_eq!(row.last_ok_ts, None);
}

#[tokio::test]
async fn failed_native_calls_never_apply_state_or_advance_the_cursor() {
    let valid = input("Valid existing state.", 0.3);
    let status_reply = json!({"error": {"message": "No available model matches this selection"}});
    let valid_tool = native_tool("ticket_state", &valid);
    let mut invalid = valid;
    invalid["confidence"] = json!({"value": 2, "reason": "Not a fraction"});
    let cases = [
        (404, status_reply, "No available model"),
        (
            400,
            json!({"error": {"message": "Model does not support tool calls"}}),
            "does not support tool calls",
        ),
        (
            200,
            native_answer("wrong/model", &json!([valid_tool])),
            "different model",
        ),
        (
            200,
            native_answer(
                CODEX,
                &json!([valid_tool, native_tool("shell", &json!({}))]),
            ),
            "only one ticket_state",
        ),
        (
            200,
            native_answer(CODEX, &json!([valid_tool, valid_tool])),
            "only one ticket_state",
        ),
        (
            200,
            native_answer(CODEX, &json!([native_tool("ticket_state", &invalid)])),
            "confidence outside 0..=1",
        ),
        (
            200,
            native_answer(
                CODEX,
                &json!([native_tool(
                    "ticket_state",
                    &input(&"x".repeat(33_000), 0.3)
                )]),
            ),
            "watcher output limit",
        ),
        (
            200,
            json!({"model": CODEX, "status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}, "output": [valid_tool]}),
            "max_output_tokens",
        ),
    ];
    for (status, reply, diagnostic) in cases {
        let world = World::native();
        let gateway = Arc::new(Gateway::default());
        let deps = world.deps(&gateway);
        store_value(&world.db, KEY, WATCHERS_MODEL, CODEX_HIGH, T0).unwrap();
        world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
        world.native_reply(200, &native_answer(CODEX, &json!([valid_tool])));
        world.tick(&deps, T0 + 10.0).await;
        let before = world.row();
        assert!(before.state.is_some());
        assert!(before.cursor.is_some());

        world.append("m2", "assistant", "Still working.", "2026-12-01T12:00:01Z");
        world.native_reply(status, &reply);
        world.tick(&deps, T0 + 40.0).await;
        let after = world.row();
        assert_eq!(after.state, before.state);
        assert_eq!(after.cursor, before.cursor);
        assert_eq!(after.failures, 1);
        let error = after.error.unwrap();
        assert!(error.contains(diagnostic), "{error}");
        assert!(gateway.requests.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn excess_native_output_keeps_the_state_and_cursor_even_with_a_valid_tool() {
    for stream in ["stdout", "stderr"] {
        let world = World::native();
        let gateway = Arc::new(Gateway::default());
        let deps = world.deps(&gateway);
        store_value(&world.db, KEY, WATCHERS_MODEL, CODEX_HIGH, T0).unwrap();
        world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
        let answer = |summary| {
            native_answer(
                CODEX,
                &json!([native_tool("ticket_state", &input(summary, 0.3))]),
            )
        };
        world.native_reply(200, &answer("Started."));
        world.tick(&deps, T0 + 10.0).await;
        let before = world.row();
        assert!(before.state.is_some());
        assert!(before.cursor.is_some());

        let mut next = answer("Still working.");
        let excess = "x".repeat(256 * 1024 + 1);
        if stream == "stdout" {
            next["padding"] = json!(excess);
        } else {
            std::fs::write(world.dir.path().join("stderr.txt"), excess).unwrap();
        }
        world.native_reply(200, &next);
        world.append("m2", "assistant", "Continue.", "2026-12-01T12:00:01Z");
        world.tick(&deps, T0 + 40.0).await;
        let after = world.row();
        assert_eq!(after.state, before.state, "{stream}");
        assert_eq!(after.cursor, before.cursor, "{stream}");
        assert_eq!(after.failures, 1, "{stream}");
        assert!(
            after.error.unwrap().contains("model output limit"),
            "{stream}"
        );
        assert!(gateway.requests.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn native_reply_accepts_literal_ids_and_refuses_a_mismatched_identity() {
    for (model, wrong) in [
        (
            "openrouter/deepseek/deepseek-v3:batch",
            "openrouter/deepseek/deepseek-v3",
        ),
        (
            "openrouter/deepseek/deepseek-v3:high",
            "openrouter/deepseek/deepseek-v3:medium",
        ),
    ] {
        let world = World::native();
        let gateway = Arc::new(Gateway::default());
        let deps = world.deps(&gateway);
        store_value(&world.db, KEY, WATCHERS_MODEL, model, T0).unwrap();
        let valid = json!([native_tool(
            "ticket_state",
            &input("Literal model ran.", 0.3)
        )]);
        world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
        world.native_reply(200, &native_answer(model, &valid));
        world.tick(&deps, T0 + 10.0).await;
        let before = world.row();
        assert!(before.state.is_some());
        assert!(before.cursor.is_some());
        assert_eq!(before.error, None);

        let different = json!([native_tool("ticket_state", &input("Wrong model ran.", 0.4))]);
        world.append("m2", "assistant", "Still working.", "2026-12-01T12:00:01Z");
        world.native_reply(200, &native_answer(wrong, &different));
        world.tick(&deps, T0 + 40.0).await;
        let after = world.row();
        assert_eq!(after.state, before.state);
        assert_eq!(after.cursor, before.cursor);
        assert_eq!(after.failures, 1);
        let error = after.error.unwrap();
        assert!(error.contains("different model"), "{error}");
    }
}

#[tokio::test]
async fn a_malformed_model_is_refused_at_save_and_tick() {
    let world = World::unconfigured();
    let gateway = Arc::new(Gateway::default());
    let model = "@fast";
    let save = set_setting(
        &world.db,
        &world.env,
        KEY,
        WATCHERS_MODEL,
        model,
        T0,
        &Writer::default(),
    );
    assert!(
        save.unwrap_err()
            .message()
            .contains("choose an OMP model as provider/model")
    );
    store_value(&world.db, KEY, WATCHERS_MODEL, model, T0).unwrap();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    world.tick(&world.deps(&gateway), T0 + 10.0).await;
    assert!(world.row().error.unwrap().contains("watchers.model"));
    assert!(gateway.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_without_the_tool_call_names_its_stop_reason() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    gateway.answer(json!({
        "content": [{"type": "text", "text": "Let me think about the state"}],
        "stop_reason": "max_tokens",
    }));
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(world.state(), None);
    let error = world.row().error.unwrap();
    assert!(error.contains("max_tokens"), "{error}");
}

#[tokio::test]
async fn no_new_turns_calls_no_model_and_keeps_the_state() {
    let world = World::new();
    world.append("m1", "user", "Do the thing.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let before = world.state();
    world.tick(&deps, T0 + 45.0).await;
    assert_eq!(gateway.requests.lock().unwrap().len(), 1, "no second call");
    assert_eq!(world.state(), before);
    assert_eq!(world.row().last_run_ts, Some(T0 + 45.0));
}

/// A wait card is what the session said it waits for, not what it does: while it keeps working under the card (rebasing,
/// pushing while CI runs) its watcher reads the new turns; once it goes quiet, a run calls no model and the row reads
/// held, its last state from before.
#[tokio::test]
async fn a_ticket_with_an_open_wait_card_is_watched_while_its_session_works_and_held_once_quiet() {
    let world = World::new();
    world
        .db
        .conn()
        .execute(
            "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
             VALUES (?, ?, 'wait', 'pr-checks-done', 'o/r#1', 'Waits for checks on o/r#1', ?, ?)",
            rusqlite::params![KEY, SLUG, SESSION, T0],
        )
        .unwrap();
    store::ensure_open(&world.db, T0 + 1.0).unwrap();
    assert!(
        world.row().next_run_ts.is_some(),
        "the card does not pause the row"
    );
    world.append(
        "m1",
        "user",
        "Rebase while CI runs.",
        "2026-12-01T12:00:00Z",
    );
    world.append(
        "m2",
        "assistant",
        "Rebased and pushed.",
        "2026-12-01T12:00:01Z",
    );
    let gateway = Arc::new(Gateway::default());
    gateway.answer(answer(&input("Rebased under the wait.", 0.6)));
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(gateway.requests.lock().unwrap().len(), 1);
    assert_eq!(world.state().unwrap()["summary"], "Rebased under the wait.");
    let live = store::view(&world.db, KEY, SLUG, T0 + 20.0)
        .unwrap()
        .unwrap();
    assert!(!live.held, "a session working under its card reads live");

    world.tick(&deps, T0 + 45.0).await;
    world.tick(&deps, T0 + 600.0).await;
    assert_eq!(
        gateway.requests.lock().unwrap().len(),
        1,
        "no new turns: no model call, card or not"
    );
    let quiet = store::view(&world.db, KEY, SLUG, T0 + 600.0)
        .unwrap()
        .unwrap();
    assert!(quiet.held, "quiet under its card: the last state is held");
    assert!(!quiet.stale, "a held row is not late");
    assert_eq!(quiet.state.unwrap().summary, "Rebased under the wait.");

    world.append("m3", "user", "CI red: fix it.", "2026-12-01T12:10:00Z");
    gateway.answer(answer(&input("Fixing the red check.", 0.65)));
    world.tick(&deps, T0 + 630.0).await;
    assert_eq!(gateway.requests.lock().unwrap().len(), 2);
    let back = store::view(&world.db, KEY, SLUG, T0 + 640.0)
        .unwrap()
        .unwrap();
    assert!(!back.held, "new turns under the card read live again");
    assert_eq!(back.state.unwrap().summary, "Fixing the red check.");
}

#[tokio::test]
async fn an_invalid_answer_keeps_the_previous_state_and_backs_off() {
    let world = World::new();
    world.append("m1", "user", "Do the thing.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    // A tool input missing every required field: the schema refuses it.
    gateway.answer(json!({"content": [{"type": "tool_use", "name": "ticket_state", "input": {"summary": "s"}}], "stop_reason": "tool_use"}));
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(world.state(), None);
    let row = world.row();
    assert!(row.error.is_some(), "the failure is visible");
    assert_eq!(row.failures, 1);
    assert_eq!(row.next_run_ts, Some(T0 + 10.0 + 60.0), "interval × 2");
    // A valid answer clears it.
    world.append("m2", "assistant", "Done.", "2026-12-01T12:00:01Z");
    gateway.answer(answer(&input("Built it.", 0.5)));
    world.tick(&deps, T0 + 80.0).await;
    let row = world.row();
    assert_eq!(row.error, None);
    assert_eq!(row.failures, 0);
}

#[tokio::test]
async fn the_previous_state_is_carried_into_the_next_prompt() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    gateway.answer(answer(&input("Opened.", 0.1)));
    world.tick(&deps, T0 + 10.0).await;
    world.append("m2", "assistant", "Working.", "2026-12-01T12:00:01Z");
    gateway.answer(answer(&input("Working.", 0.4)));
    world.tick(&deps, T0 + 45.0).await;
    let state = world.state().unwrap();
    assert_eq!(state["summary"], "Working.");
    let prompt = &gateway.prompts()[1];
    assert!(prompt.contains("\"summary\":\"Opened.\""), "{prompt}");
}

#[tokio::test]
async fn the_model_row_is_read_each_tick() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    store_value(&world.db, KEY, WATCHERS_MODEL, "mimic/claude-haiku-5-5", T0).unwrap();
    world.append("m2", "assistant", "Working.", "2026-12-01T12:00:01Z");
    world.tick(&deps, T0 + 45.0).await;
    let requests = gateway.requests.lock().unwrap();
    assert_eq!(requests[0]["body"]["model"], "claude-sonnet-5-5");
    assert_eq!(requests[1]["body"]["model"], "claude-haiku-5-5");
    assert!(
        requests[1]["body"].get("output_config").is_none(),
        "no level, no effort"
    );
}

#[tokio::test]
async fn the_milestones_cap_what_the_model_claims() {
    // The model says 97% with no pull request; the band for a ticket with none is 0.8.
    let world = World::new();
    world.append("m1", "assistant", "Wrote it.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    gateway.answer(answer(&input("Wrote it.", 0.97)));
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(world.state().unwrap()["progress"], 0.8);

    // A pull request exists (a ready slot, so no review yet): 0.85, never the 90% the model claims.
    ready_slot(
        &world.db,
        KEY,
        &ReadySlot {
            repo: "o/vigie",
            base: "main",
            pr: 7,
            slug: SLUG,
            session: SESSION,
            head: "1111111111111111111111111111111111111111",
        },
        T0,
    );
    world.append("m2", "assistant", "Opened #7.", "2026-12-01T12:00:01Z");
    gateway.answer(answer(&input("Opened #7.", 0.97)));
    world.tick(&deps, T0 + 45.0).await;
    assert_eq!(world.state().unwrap()["progress"], 0.85);
}

#[tokio::test]
async fn a_merged_open_ticket_never_reads_done_while_the_model_hedges() {
    let world = World::new();
    let slot = ready_slot(
        &world.db,
        KEY,
        &ReadySlot {
            repo: "o/vigie",
            base: "main",
            pr: 7,
            slug: SLUG,
            session: SESSION,
            head: "1111111111111111111111111111111111111111",
        },
        T0,
    );
    crate::merge::slots::event(&world.db, KEY, slot.slot_no, T0 + 20.0, "merged", "sha").unwrap();
    world.append("m1", "assistant", "Merged.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    gateway.answer(answer(&input("Merged, closing.", 0.9)));
    world.tick(&deps, T0 + 30.0).await;
    // Merged is not done: the session still closes its ticket, so the bar stays under 100%.
    assert_eq!(world.state().unwrap()["progress"], 0.9);
}

#[tokio::test]
async fn a_long_turn_window_keeps_the_newest_entries() {
    let world = World::new();
    for i in 0..30 {
        world.append(
            &format!("m{i}"),
            "assistant",
            &format!("entry {i} {}", "x".repeat(900)),
            "2026-12-01T12:00:00Z",
        );
    }
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let prompt = &gateway.prompts()[0];
    assert!(prompt.contains("earlier entries omitted"), "a marker");
    assert!(prompt.contains("entry 29"), "the newest stays");
    assert!(!prompt.contains("entry 0 "), "the oldest is cut");
}

#[tokio::test]
async fn a_rewritten_session_restarts_the_cursor() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(gateway.requests.lock().unwrap().len(), 1);
    // The file shrank under the cursor: a fresh session, read from its tail.
    world.append("again", "user", "A new beginning.", "2026-12-01T12:05:00Z");
    gateway.answer(answer(&input("Restarted.", 0.1)));
    world.tick(&deps, T0 + 45.0).await;
    assert_eq!(gateway.requests.lock().unwrap().len(), 2);
    assert_eq!(world.state().unwrap()["summary"], "Restarted.");
    let _ = &world.dir;
}

#[tokio::test]
async fn a_restart_keeps_the_schedule_and_resumes_the_cursor() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let schedule = world.row().next_run_ts.expect("a schedule");
    // The daemon comes back: its backfill adds no row, the stored schedule is due as it stands, and the next run reads
    // only what the cursor left.
    let db = Db::open(&overlord_db::path_in(world.dir.path()), &world.env).unwrap();
    assert_eq!(store::ensure_open(&db, T0 + 20.0).unwrap(), 0);
    assert_eq!(
        store::claim_due(&db, schedule, 2).unwrap(),
        vec![store::Claimed {
            workspace: KEY.to_owned(),
            slug: SLUG.to_owned()
        }]
    );
    world.append("m2", "assistant", "Working.", "2026-12-01T12:00:01Z");
    world.tick(&deps, schedule).await;
    let prompt = &gateway.prompts()[1];
    assert!(prompt.contains("Working."), "{prompt}");
    assert!(!prompt.contains("Start."), "{prompt}");
}

#[tokio::test]
async fn a_skip_when_the_session_does_not_exist_yet() {
    let world = World::new();
    std::fs::remove_file(&world.session).unwrap();
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert!(gateway.requests.lock().unwrap().is_empty());
    assert_eq!(world.state(), None);
    assert!(world.row().next_run_ts.is_some(), "scheduled again");
}

#[tokio::test]
async fn the_panel_read_and_subject_show_carry_the_watcher() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let table = crate::swarm::table::table_json(&world.db, KEY, false, T0 + 20.0).unwrap();
    let ticket = &table.subjects[0];
    let watcher = ticket.watcher.as_ref().expect("the panel carries it");
    assert_eq!(
        watcher.state.as_ref().unwrap().summary,
        "Built the watchers."
    );
    assert!(!watcher.stale);
    assert!(watcher.last_ok.is_some());
    // A row created by the backfill has no state yet: the key is there, its state null.
    let other = World::new();
    let table = crate::swarm::table::table_json(&other.db, KEY, false, T0).unwrap();
    let watcher = table.subjects[0].watcher.as_ref().unwrap();
    assert!(watcher.state.is_none());
    assert!(!watcher.stale);
    let _ = &world.dir;
}

#[tokio::test]
async fn a_reused_session_whose_recorded_file_is_the_previous_tickets_reads_none_of_it() {
    let world = World::new();
    // The session's previous ticket, closed before this one was created: its file is still the one recorded.
    world.append(
        "old1",
        "user",
        "Previous ticket: retry the handshake.",
        "2026-11-30T20:00:00Z",
    );
    world.append(
        "old2",
        "assistant",
        "Closed the previous ticket as superseded.",
        "2026-11-30T23:59:00Z",
    );
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert!(
        gateway.requests.lock().unwrap().is_empty(),
        "no model call on another ticket's turns: {:?}",
        gateway.prompts()
    );
    assert_eq!(world.state(), None);
    assert!(world.row().next_run_ts.is_some(), "scheduled again");
    // The snapshot records this ticket's file: its turns are read.
    let fresh = world.dir.path().join("fresh.jsonl");
    append_to(
        &fresh,
        "m1",
        "user",
        "Move the scout to MCP.",
        "2026-12-01T00:00:06Z",
    );
    set_session_file(&world.db, KEY, SESSION, fresh.to_str()).unwrap();
    world.tick(&deps, T0 + 45.0).await;
    let prompts = gateway.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(
        prompts[0].contains("Move the scout to MCP."),
        "{}",
        prompts[0]
    );
    assert!(!prompts[0].contains("Previous ticket"), "{}", prompts[0]);
    assert_eq!(world.state().unwrap()["summary"], "Built the watchers.");
}

#[tokio::test]
async fn a_ticket_started_after_waiting_reads_no_turn_from_before_its_start() {
    let world = World::new();
    // Created at CREATED, it waited while the session finished its previous ticket in the same file.
    world.append(
        "old1",
        "assistant",
        "Previous ticket: merged and closed.",
        "2026-12-01T00:30:00Z",
    );
    // 2026-12-01T01:00:00Z: the minute pass starts it.
    crate::swarm::start::mark_started(&world.db, KEY, SLUG, CREATED + 3600.0).unwrap();
    world.append("m1", "user", "This ticket's brief.", "2026-12-01T01:00:01Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let prompts = gateway.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(
        prompts[0].contains("This ticket's brief."),
        "{}",
        prompts[0]
    );
    assert!(!prompts[0].contains("Previous ticket"), "{}", prompts[0]);
}

#[tokio::test]
async fn a_ticket_assigned_to_a_reused_session_reads_no_turn_from_before_the_assign() {
    let world = World::new();
    crate::store::tickets::unassign(&world.db, KEY, SLUG, CREATED + 60.0).unwrap();
    world.append(
        "old1",
        "assistant",
        "Previous ticket: merged and closed.",
        "2026-12-01T00:30:00Z",
    );
    // 2026-12-01T01:00:00Z: handed back to the session, nothing sent.
    crate::store::tickets::assign(&world.db, KEY, SLUG, SESSION, CREATED + 3600.0).unwrap();
    store::ensure_open(&world.db, T0).unwrap();
    world.append("m1", "user", "Take this ticket.", "2026-12-01T01:00:01Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    let prompts = gateway.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Take this ticket."), "{}", prompts[0]);
    assert!(!prompts[0].contains("Previous ticket"), "{}", prompts[0]);
}

/// A model gateway that never answers, counting its calls: every run that reaches it stays in flight.
#[derive(Debug, Default)]
struct Silent {
    calls: Mutex<usize>,
}

impl Transport for Silent {
    fn send<'a>(
        &'a self,
        _method: &'a str,
        _url: &'a str,
        _headers: &'a [(&'a str, &'a str)],
        _body: Option<String>,
        _timeout: Duration,
    ) -> BoxFuture<'a, Reply> {
        *self.calls.lock().unwrap() += 1;
        Box::pin(std::future::pending())
    }
}

impl World {
    /// Another session on its own open ticket, one turn in its file.
    fn another_ticket(&self, n: u8) {
        let session = format!("Agent {n}");
        self.db
            .conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
                rusqlite::params![KEY, session, T0],
            )
            .unwrap();
        self.db
            .conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                rusqlite::params![KEY, format!("ticket-{n}"), session, CREATED],
            )
            .unwrap();
        let file = self.dir.path().join(format!("session-{n}.jsonl"));
        append_to(&file, "m1", "user", "Do the thing.", "2026-12-01T12:00:00Z");
        set_session_file(&self.db, KEY, &session, file.to_str()).unwrap();
    }

    /// The rows a pass at `at` claimed (pushed past it) and the ones still due.
    fn claimed_and_due(&self, at: f64) -> (usize, usize) {
        let next: Vec<f64> = self
            .db
            .conn()
            .prepare("SELECT next_run_ts FROM watchers WHERE workspace=?")
            .unwrap()
            .query_map([KEY], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let claimed = next.iter().filter(|ts| **ts > at).count();
        (claimed, next.len() - claimed)
    }

    fn old_history_point(&self, now: f64) {
        self.db
            .conn()
            .execute(
                "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES (?, ?, ?, '{}')",
                rusqlite::params![KEY, SLUG, now - (Self::history_days() + 1.0) * 86_400.0],
            )
            .unwrap();
    }

    /// `watchers.history-days` at its code default, in days: the point this fixture writes sits one day past it.
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of days"
    )]
    fn history_days() -> f64 {
        crate::config::stored::WATCHER_HISTORY_DAYS as f64
    }

    fn history_points(&self) -> i64 {
        self.db
            .conn()
            .query_row("SELECT COUNT(*) FROM watcher_history", [], |r| r.get(0))
            .unwrap()
    }
}

/// Let the spawned runs move until `ready` holds (a current-thread runtime: yielding is what moves them).
async fn until(ready: impl Fn() -> bool) {
    for _ in 0..20_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    assert!(ready(), "never ready");
}

/// One pass starts at most `MAX_RUNS` model calls, leaving the other due tickets for a later pass; a pass while they
/// are in flight starts none, and the history is pruned once a day, not every pass.
#[tokio::test]
async fn a_pass_runs_two_tickets_at_once_and_prunes_the_history_once_a_day() {
    let world = World::new();
    world.append("m1", "user", "Do the thing.", "2026-12-01T12:00:00Z");
    world.another_ticket(2);
    world.another_ticket(3);
    store::ensure_open(&world.db, T0).unwrap();
    let first = T0 + FIRST_DELAY;
    world.old_history_point(first);
    let silent = Arc::new(Silent::default());
    let deps = Arc::new(WatcherDeps {
        http: silent.clone(),
        env: world.env.clone(),
        jitter: Arc::new(|| 0.0),
    });
    let clock = FakeClock::new(first);
    let (dir, env) = (world.dir.path().to_path_buf(), world.env.clone());
    let open_db: OpenDb = Arc::new(move || Db::open(&overlord_db::path_in(&dir), &env));
    let mut watchers = WatcherLoop::with(open_db, deps, Arc::new(clock.clone()));

    watchers.pass().await;
    until(|| *silent.calls.lock().unwrap() == 2).await;
    assert_eq!(world.claimed_and_due(first), (2, 1));
    assert_eq!(world.history_points(), 0);

    world.old_history_point(first);
    clock.advance(Duration::from_secs(1));
    watchers.pass().await;
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
    assert_eq!(*silent.calls.lock().unwrap(), 2);
    assert_eq!(world.claimed_and_due(first + 1.0), (2, 1));
    assert_eq!(world.history_points(), 1);
}

#[tokio::test]
async fn a_tick_pauses_a_row_whose_ticket_closed_lost_its_session_or_whose_watchers_were_turned_off()
 {
    for case in ["closed", "unassigned", "disabled"] {
        let world = World::new();
        world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
        match case {
            "closed" => {
                world
                    .db
                    .conn()
                    .execute(
                        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=?",
                        rusqlite::params![T0 + 1.0, KEY, SLUG],
                    )
                    .unwrap();
            }
            "unassigned" => {
                world
                    .db
                    .conn()
                    .execute(
                        "UPDATE subjects SET session=NULL WHERE workspace=? AND slug=?",
                        rusqlite::params![KEY, SLUG],
                    )
                    .unwrap();
            }
            _ => store_value(&world.db, KEY, WATCHERS_ENABLED, "off", T0).unwrap(),
        }
        let gateway = Arc::new(Gateway::default());
        let deps = world.deps(&gateway);
        assert!(world.row().next_run_ts.is_some(), "{case}: armed before");
        world.tick(&deps, T0 + 10.0).await;
        assert!(gateway.requests.lock().unwrap().is_empty(), "{case}");
        assert_eq!(world.row().next_run_ts, None, "{case}: paused");
        assert_eq!(world.state(), None, "{case}");
    }
}

#[tokio::test]
async fn a_tick_on_a_paused_or_unknown_row_calls_no_model_and_changes_nothing() {
    let world = World::new();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    let open = || Db::open(&overlord_db::path_in(world.dir.path()), &world.env).unwrap();
    run::tick(open(), KEY, "ghost", &deps, T0 + 10.0)
        .await
        .unwrap();
    store::pause(&world.db, KEY, SLUG).unwrap();
    let before = world.row();
    run::tick(open(), KEY, SLUG, &deps, T0 + 10.0)
        .await
        .unwrap();
    assert!(gateway.requests.lock().unwrap().is_empty());
    assert_eq!(world.row(), before);
}

#[tokio::test]
async fn a_session_with_no_recorded_file_is_skipped_and_scheduled_again() {
    let world = World::new();
    set_session_file(&world.db, KEY, SESSION, None).unwrap();
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert!(gateway.requests.lock().unwrap().is_empty());
    let row = world.row();
    assert_eq!(row.next_run_ts, Some(T0 + 40.0));
    assert_eq!(row.failures, 0);
    assert_eq!(row.error, None);
}

#[tokio::test]
async fn every_third_consecutive_failure_is_logged_once_with_its_count() {
    let (_log, logs) = capture();
    let world = World::new();
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    for n in 1..=3 {
        world.append(&format!("m{n}"), "user", "Go.", "2026-12-01T12:00:00Z");
        gateway.answer(json!({"content": [], "stop_reason": "refusal"}));
        world.tick(&deps, T0 + f64::from(n) * 100.0).await;
        assert_eq!(world.row().failures, i64::from(n));
    }
    let text = logs.text();
    assert_eq!(text.matches("(failure ").count(), 1, "{text}");
    assert!(
        text.contains(&format!(
            "watchers: {KEY}/{SLUG}: Mimic's model refused to answer (stop_reason refusal) (failure 3)"
        )),
        "{text}"
    );
}

#[tokio::test]
async fn an_empty_model_row_calls_the_default_model() {
    let world = World::new();
    store_value(&world.db, KEY, WATCHERS_MODEL, "", T0).unwrap();
    world.append("m1", "user", "Start.", "2026-12-01T12:00:00Z");
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    assert_eq!(world.row().model.as_deref(), Some(WATCHERS_MODEL_DEFAULT));
    assert_eq!(
        gateway.requests.lock().unwrap()[0]["body"]["model"],
        "claude-sonnet-5-5"
    );
}

#[tokio::test]
async fn a_session_file_that_shrank_under_the_cursor_is_read_again_from_its_tail_and_logged() {
    let world = World::new();
    world.append("m1", "user", "Start the work.", "2026-12-01T12:00:00Z");
    world.append(
        "m2",
        "assistant",
        "Reading the code.",
        "2026-12-01T12:00:01Z",
    );
    let gateway = Arc::new(Gateway::default());
    let deps = world.deps(&gateway);
    world.tick(&deps, T0 + 10.0).await;
    std::fs::write(&world.session, "").unwrap();
    world.append("n1", "user", "Fresh.", "2026-12-01T12:05:00Z");
    let (_log, logs) = capture();
    gateway.answer(answer(&input("Restarted.", 0.1)));
    world.tick(&deps, T0 + 45.0).await;
    let text = logs.text();
    assert!(
        text.contains(&format!(
            "watchers: {KEY}/{SLUG}: session cursor reset (file shrank below the cursor ("
        )) && text.contains("); reading from its tail"),
        "{text}"
    );
    assert!(gateway.prompts()[1].contains("Fresh."));
    assert_eq!(world.state().unwrap()["summary"], "Restarted.");
}

#[tokio::test]
async fn a_pass_that_cannot_open_its_db_says_so_and_runs_nothing() {
    let (_log, logs) = capture();
    let world = World::new();
    let silent = Arc::new(Silent::default());
    let deps = Arc::new(WatcherDeps {
        http: silent.clone(),
        env: world.env.clone(),
        jitter: Arc::new(|| 0.0),
    });
    let open_db: OpenDb = Arc::new(|| Err(overlord_core::Error::internal("db is locked")));
    let mut watchers = WatcherLoop::with(open_db, deps, Arc::new(FakeClock::new(T0 + FIRST_DELAY)));
    watchers.pass().await;
    assert!(
        logs.text().contains("watchers: no db handle: db is locked"),
        "{}",
        logs.text()
    );
    assert_eq!(*silent.calls.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_run_that_cannot_open_its_own_db_handle_is_logged_and_calls_no_model() {
    let (_log, logs) = capture();
    let world = World::new();
    let silent = Arc::new(Silent::default());
    let deps = Arc::new(WatcherDeps {
        http: silent.clone(),
        env: world.env.clone(),
        jitter: Arc::new(|| 0.0),
    });
    let (dir, env) = (world.dir.path().to_path_buf(), world.env.clone());
    let opened = Arc::new(Mutex::new(0_u32));
    let counter = Arc::clone(&opened);
    // The loop's own handle opens; every run's does not.
    let open_db: OpenDb = Arc::new(move || {
        let mut n = counter.lock().unwrap();
        *n += 1;
        if *n == 1 {
            Db::open(&overlord_db::path_in(&dir), &env)
        } else {
            Err(overlord_core::Error::internal("too many open files"))
        }
    });
    let first = T0 + FIRST_DELAY;
    let mut watchers = WatcherLoop::with(open_db, deps, Arc::new(FakeClock::new(first)));
    watchers.pass().await;
    until(|| logs.text().contains("no db handle: too many open files")).await;
    assert!(
        logs.text().contains(&format!(
            "watchers: {KEY}/{SLUG}: no db handle: too many open files"
        )),
        "{}",
        logs.text()
    );
    assert_eq!(
        *silent.calls.lock().unwrap(),
        0,
        "no model call without a handle"
    );
    assert_eq!(
        world.claimed_and_due(first),
        (1, 0),
        "claimed until its next schedule"
    );
}
