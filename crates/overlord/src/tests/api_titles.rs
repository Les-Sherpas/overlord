//! `POST /sessions/{id}/titles`: the chat navigator's model-written titles, through the router with a fake model.

use crate::tests::api_support;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::api::Shared;
use crate::api::stream::ChangeHub;
use crate::config::stored::{TITLES_ENABLED, TITLES_MODEL};
use crate::model::{OneShot, model_failed};
use crate::rpc::BoxFuture;
use crate::store::sessions::retire_worker;
use crate::store::stored::store_value;
use crate::titles::Titler;
use api_support::{Fixture, KEY, T0, app, post, running};
use axum::http::StatusCode;
use overlord_core::Env;
use serde_json::{Value, json};

/// A model that records each prompt and answers `stdout`, or fails when `fails`.
#[derive(Debug)]
struct FakeModel {
    calls: Mutex<Vec<(String, String)>>,
    fails: bool,
    stdout: String,
}

impl OneShot for FakeModel {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        prompt: &'a str,
        _timeout: Duration,
        _env: &'a Env,
    ) -> BoxFuture<'a, String> {
        self.calls
            .lock()
            .unwrap()
            .push((model.to_owned(), prompt.to_owned()));
        let answer = if self.fails {
            Err(model_failed("429 slow down".to_owned()))
        } else {
            Ok(self.stdout.clone())
        };
        Box::pin(async move { answer })
    }
}

fn line(value: &Value) -> String {
    format!("{value}\n")
}

/// Ann's live session: The user asks, the session answers.
fn session(f: &Fixture) -> String {
    let file = f.world.root().join("titles.jsonl");
    std::fs::write(
        &file,
        line(&json!({ "id": "1", "message": { "content": "Can we have a table of contents of the chat?", "role": "user", "timestamp": 1 }, "type": "message" }))
            + &line(&json!({ "id": "2", "message": { "content": [{ "text": "Decision: a navigator in the left gutter.", "type": "text" }], "role": "assistant", "timestamp": 2 }, "type": "message" })),
    )
    .unwrap();
    let file = file.to_str().unwrap().to_owned();
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".into(), Some(running(&file)));
    file
}

const ITEMS: &str = r#"{"items": [
    {"key": "user:1", "role": "user"},
    {"key": "assistant:2", "role": "assistant"},
    {"key": "user:99", "role": "user"}
]}"#;

struct Api {
    router: axum::Router,
    model: Arc<FakeModel>,
    titler: Arc<OnceLock<Titler>>,
}

fn api(f: &Fixture, fails: bool, stdout: &str) -> Api {
    let model = Arc::new(FakeModel {
        calls: Mutex::new(Vec::new()),
        fails,
        stdout: stdout.to_owned(),
    });
    let mut deps = f.deps();
    let call: Arc<dyn OneShot> = model.clone();
    deps.seams.titles.model = Some(call);
    let titler = Arc::clone(&deps.seams.titles.titler);
    Api {
        router: app(deps),
        model,
        titler,
    }
}

impl Api {
    async fn ask(&self) -> Value {
        let body: Value = serde_json::from_str(ITEMS).unwrap();
        let answer = post(&self.router, "/api/sessions/Ann/titles", &body).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        answer.json()
    }

    /// Until every batch started has ended.
    async fn settle(&self) {
        let titler = self.titler.get().expect("a batch was started");
        for _ in 0..200 {
            if titler.idle() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the titles never settled");
    }

    fn prompts(&self) -> Vec<String> {
        self.model
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|(_, prompt)| prompt.clone())
            .collect()
    }
}

#[tokio::test]
async fn missing_titles_are_written_once_in_the_background_then_read_from_the_table() {
    let f = Fixture::new();
    session(&f);
    let selector = "openai-codex/gpt-6.2-sol:persistent";
    store_value(&f.open_db(), KEY, TITLES_MODEL, selector, T0).unwrap();
    let a = api(
        &f,
        false,
        r#"{"1": "Table of contents for the chat?", "2": "Navigator in the left gutter."}"#,
    );
    let first = a.ask().await;
    // The unknown key is no message of the session: nothing to title, nothing pending for it.
    assert_eq!(
        first,
        json!({ "enabled": true, "pending": 2, "titles": [] })
    );
    a.settle().await;
    let prompts = a.prompts();
    assert_eq!(prompts.len(), 1, "one call for the batch");
    assert_eq!(a.model.calls.lock().unwrap()[0].0, selector);
    assert!(prompts[0].contains(
        r#"{"id":"1","who":"user","text":"Can we have a table of contents of the chat?"}"#
    ));
    assert!(prompts[0].contains(
        r#"{"id":"2","who":"agent","text":"Decision: a navigator in the left gutter."}"#
    ));
    let second = a.ask().await;
    assert_eq!(
        second,
        json!({ "enabled": true, "pending": 0, "titles": [
            { "key": "assistant:2", "role": "assistant", "title": "Navigator in the left gutter" },
            { "key": "user:1", "role": "user", "title": "Table of contents for the chat?" },
        ]})
    );
    assert_eq!(
        a.prompts().len(),
        1,
        "a kept title is never asked for again"
    );
    // Another API over the same db (overlordd restarted) reads the same rows.
    let b = api(&f, false, "{}");
    assert_eq!(b.ask().await["titles"].as_array().unwrap().len(), 2);
    assert_eq!(b.prompts(), Vec::<String>::new());
}

#[tokio::test]
async fn a_failed_batch_is_not_asked_again_while_it_waits_out_its_failure() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, true, "");
    assert_eq!(a.ask().await["pending"], json!(2));
    a.settle().await;
    assert_eq!(
        a.ask().await,
        json!({ "enabled": true, "pending": 0, "titles": [] })
    );
    assert_eq!(a.prompts().len(), 1);
}

#[tokio::test]
async fn an_answer_that_skips_a_message_titles_the_rest() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, false, "```json\n{\"2\": \"Gutter navigator\"}\n```");
    a.ask().await;
    a.settle().await;
    let again = a.ask().await;
    assert_eq!(again["pending"], json!(0));
    assert_eq!(
        again["titles"],
        json!([{ "key": "assistant:2", "role": "assistant", "title": "Gutter navigator" }])
    );
}

#[tokio::test]
async fn titles_off_answers_nothing_and_calls_no_model() {
    let f = Fixture::new();
    session(&f);
    store_value(&f.open_db(), KEY, TITLES_ENABLED, "off", T0).unwrap();
    let a = api(&f, false, "{}");
    assert_eq!(
        a.ask().await,
        json!({ "enabled": false, "pending": 0, "titles": [] })
    );
    assert!(a.titler.get().is_none());
}

#[tokio::test]
async fn an_ask_is_titled_from_its_form_s_words() {
    let f = Fixture::new();
    let file = session(&f);
    let form = r#"<form><p>Ship it now?</p><input type="radio" name="go" value="yes"></form>"#;
    let ask = json!({ "id": "3", "message": { "content": [{ "arguments": { "html": form }, "id": "k1", "name": "ask", "type": "toolCall" }], "role": "assistant", "timestamp": 3 }, "type": "message" });
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&line(&ask));
    std::fs::write(&file, text).unwrap();
    let a = api(&f, false, "{}");
    let body = json!({ "items": [{ "key": "assistant:3", "role": "ask" }] });
    let answer = post(&a.router, "/api/sessions/Ann/titles", &body).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(answer.json()["pending"], json!(1));
    a.settle().await;
    let prompts = a.prompts();
    assert!(
        prompts[0].contains(r#""who":"agent","text":"Ship it now?""#),
        "{prompts:?}"
    );
}

#[tokio::test]
async fn a_body_without_items_is_refused() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, false, "{}");
    let answer = post(&a.router, "/api/sessions/Ann/titles", &json!({})).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.text);
}

#[tokio::test]
async fn a_titled_batch_moves_its_sessions_generation_and_no_other() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, false, "```json\n{\"2\": \"Gutter navigator\"}\n```");
    a.ask().await;
    a.settle().await;
    let titler = a.titler.get().unwrap();
    assert_eq!(titler.generation(KEY, "Ann"), 1);
    assert_eq!(titler.generation(KEY, "Bob"), 0);
}

#[tokio::test]
async fn a_failed_batch_moves_its_sessions_generation_too() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, true, "");
    a.ask().await;
    a.settle().await;
    assert_eq!(a.titler.get().unwrap().generation(KEY, "Ann"), 1);
}

#[tokio::test]
async fn the_change_stream_forgets_the_generation_of_a_session_that_left_the_roster() {
    let f = Fixture::new();
    session(&f);
    let a = api(&f, false, "```json\n{\"2\": \"Gutter navigator\"}\n```");
    a.ask().await;
    a.settle().await;
    let titler = a.titler.get().unwrap();
    assert_eq!(titler.generation(KEY, "Ann"), 1);
    retire_worker(&f.open_db(), KEY, "Ann", T0, true).unwrap();
    let mut deps = f.deps();
    deps.seams.titles.titler = Arc::clone(&a.titler);
    let deps: Shared = Arc::new(deps);
    let hub = ChangeHub::new(Duration::from_millis(10));
    let _stream = hub.subscribe(&deps, KEY);
    for _ in 0..300 {
        if titler.generation(KEY, "Ann") == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("Ann's generation outlived her place in the roster");
}
