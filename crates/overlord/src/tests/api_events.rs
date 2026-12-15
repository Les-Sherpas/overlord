//! Every case of the TS transcript and events API tests, and the transcript/events cases of the TS API server tests
//! ("an rpc session's … transcript from its live session", "…one
//! with no session are 404", "events need the token and a valid cursor"), through `api::transcript`, `api::events`
//! and the router.
//!
//! The TS cursor tests (all four cases) are already translated where `readSession` was ported, in
//! `src/session_files/cursor.rs`'s unit tests; they are not repeated here.
//! Left out: "never arms the heartbeat of a stream that ended during its replay" swaps `setInterval`; here it checks
//! what that guards, that such a stream ends at once (no heartbeat task is spawned for it).

use crate::tests::api_support;

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use crate::api::events::{
    EventId, EventsFrom, EventsOptions, decode_event_id, encode_event_id, join_read, open_events,
};
use crate::api::transcript::{
    EntryCursor, RESULT_CUT, Transcript, TranscriptEntry, decode_cursor, encode_cursor, entry_key,
    message_entries, transcript,
};
use crate::rpc::watch::{Queue, WatchCursor, WatchFrame};
use crate::session_files::entry::Entry;
use crate::store::sessions::set_session_file;
use api_support::{As, FakeBackend, Fixture, KEY, TOKEN, app, get, running, send};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use base64::Engine as _;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt as _;

fn line(value: &Value) -> String {
    format!("{value}\n")
}

fn append(path: &Path, text: &str) {
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn obj(value: Value) -> Entry {
    let Value::Object(map) = value else {
        panic!("not an object: {value}")
    };
    map
}

fn read(file: &Path, after: Option<&EntryCursor>, internal: bool) -> Transcript {
    transcript(file.to_str().unwrap(), after, internal)
}

fn cursor(text: &str) -> EntryCursor {
    decode_cursor(text).unwrap_or_else(|| panic!("{text} is no cursor"))
}

fn call_id(e: &TranscriptEntry) -> Value {
    e.call.as_ref().map_or(Value::Null, |c| json!(c.id))
}

// ---------------------------------------------------------------------------------------------- transcript.test.ts

/// The `beforeEach` session: a header, a user's words, a turn with thinking and two calls, a result, a wake notice,
/// a hidden aside, a developer message and a usage record.
fn base_session() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.jsonl");
    let lines = [
        json!({ "id": "h", "timestamp": "2026-11-23T10:00:00.000Z", "type": "session" }),
        json!({
            "id": "a1",
            "message": { "content": "hello", "role": "user", "timestamp": 1000 },
            "timestamp": "2026-11-23T10:00:01.000Z",
            "type": "message",
        }),
        json!({
            "id": "a2",
            "message": {
                "content": [
                    { "thinking": "weighing it", "type": "thinking" },
                    { "text": "on it", "type": "text" },
                    { "arguments": { "command": "bun test\nmore" }, "id": "c1", "name": "bash", "type": "toolCall" },
                    { "arguments": "{\"path\":\"src/a.ts\"}", "id": "c2", "name": "read", "type": "toolCall" },
                ],
                "role": "assistant",
                "timestamp": 2000,
            },
            "timestamp": "2026-11-23T10:00:02.000Z",
            "type": "message",
        }),
        json!({
            "id": "a3",
            "message": {
                "content": [{ "text": "ok", "type": "text" }],
                "isError": false,
                "role": "toolResult",
                "timestamp": 3000,
                "toolCallId": "c1",
                "toolName": "bash",
            },
            "timestamp": "2026-11-23T10:00:03.000Z",
            "type": "message",
        }),
        json!({
            "content": "check your mail",
            "customType": "async-result",
            "display": true,
            "id": "w1",
            "timestamp": "2026-11-23T10:00:03.500Z",
            "type": "custom_message",
        }),
        json!({ "content": "hidden aside", "display": false, "id": "w2", "type": "custom_message" }),
        json!({ "id": "d1", "message": { "content": "system", "role": "developer" }, "type": "message" }),
        json!({ "id": "u1", "timestamp": "2026-11-23T10:00:04.000Z", "type": "model_usage" }),
    ];
    fs::write(&file, lines.iter().map(line).collect::<String>()).unwrap();
    (dir, file)
}

#[test]
fn keeps_every_part_agent_shows_words_thinking_one_line_per_call_each_result_by_its_call_notices() {
    let (_dir, file) = base_session();
    let t = read(&file, None, true);
    let drawn: Vec<(&str, &str, Option<&str>)> = t
        .entries
        .iter()
        .map(|e| (e.role.as_str(), e.text.as_str(), e.id.as_deref()))
        .collect();
    assert_eq!(
        drawn,
        [
            ("user", "hello", Some("a1")),
            ("thinking", "weighing it", Some("a2")),
            ("assistant", "on it", Some("a2")),
            ("tool", "bash: bun test", Some("a2")),
            ("tool", "read: src/a.ts", Some("a2")),
            ("result", "ok", Some("a3")),
            ("notice", "check your mail", Some("w1")),
        ]
    );
    assert_eq!(t.entries[0].ts.as_deref(), Some("2026-11-23T10:00:01.000Z"));
    let tool = t
        .entries
        .iter()
        .find(|e| e.role.as_str() == "tool")
        .unwrap()
        .to_json();
    let result = t
        .entries
        .iter()
        .find(|e| e.role.as_str() == "result")
        .unwrap()
        .to_json();
    assert_eq!(tool["call"], json!({ "id": "c1", "name": "bash" }));
    assert_eq!(result["call"], json!({ "id": "c1", "name": "bash" }));
    assert_eq!(result["error"], json!(false));
    // The key overlordd joins live events on: the agent's role and timestamp, plus the call for a result; an injected
    // message's is `custom:` and its line's time, which the agent writes as the message's own.
    let keys: Vec<Option<&str>> = t.entries.iter().map(|e| e.key.as_deref()).collect();
    assert_eq!(
        keys,
        [
            Some("user:1000"),
            Some("assistant:2000"),
            Some("assistant:2000"),
            Some("assistant:2000"),
            Some("assistant:2000"),
            Some("toolResult:3000:c1"),
            Some("custom:1795428003500"),
        ]
    );
    assert_eq!(
        entry_key(Some(
            &json!({ "role": "toolResult", "timestamp": 3000, "toolCallId": "c1" })
        ))
        .as_deref(),
        Some("toolResult:3000:c1")
    );
    // The notice's `at` is its line's timestamp, in ms.
    assert_eq!(t.entries[6].to_json()["at"], json!(1_795_428_003_500_i64));
}

#[test]
fn says_when_a_turn_stopped_early_an_abort_with_agents_reason() {
    let (_dir, file) = base_session();
    append(
        &file,
        &line(&json!({
            "id": "a8",
            "message": {
                "content": [],
                "errorMessage": "Interrupted by user",
                "role": "assistant",
                "stopReason": "aborted",
                "timestamp": 8,
            },
            "type": "message",
        })),
    );
    let t = read(&file, None, false);
    let last = t.entries.last().unwrap();
    assert_eq!(
        (last.role.as_str(), last.text.as_str(), last.key.as_deref()),
        ("notice", "Interrupted by user", Some("assistant:8"))
    );
}

fn result_line(call: &str, name: &str, is_error: bool, text: &str, timestamp: u64) -> String {
    line(&json!({
        "id": format!("r-{call}"),
        "message": {
            "content": [{ "text": text, "type": "text" }],
            "isError": is_error,
            "role": "toolResult",
            "timestamp": timestamp,
            "toolCallId": call,
            "toolName": name,
        },
        "type": "message",
    }))
}

#[test]
fn draws_the_main_sessions_ask_as_its_form_under_its_words_and_hides_only_a_shown_asks_result() {
    let (_dir, file) = base_session();
    let ask = |id: &str, html: Value| json!({ "arguments": { "html": html }, "id": id, "name": "ask", "type": "toolCall" });
    let form = r#"<form><p>Ship it now?</p><input type="radio" name="go" value="yes"></form>"#;
    append(
        &file,
        &(line(&json!({
            "id": "q1",
            "message": {
                "content": [
                    { "text": "Two things.", "type": "text" },
                    { "arguments": { "command": "ls" }, "id": "b1", "name": "bash", "type": "toolCall" },
                    ask("k1", json!(format!("  {form}  "))),
                    ask("k2", json!("<form><textarea name=\"why\"></textarea></form>")),
                    ask("k3", json!("<form><p>Ship it?</p></form>")),
                    ask("k4", json!("<p>no form</p>")),
                    ask("k5", json!(42)),
                    { "arguments": { "question": "Ship it now?" }, "id": "k6", "name": "inline_ask", "type": "toolCall" },
                ],
                "role": "assistant",
                "timestamp": 8,
            },
            "type": "message",
        })) + &result_line("b1", "bash", false, "a.ts", 9)
            + &result_line("k1", "ask", false, "Shown to the user", 9)
            + &result_line(
                "k3",
                "ask",
                true,
                "Not shown: the form has no named control.",
                9,
            )
            + &result_line("k6", "inline_ask", false, "Shown to the user", 9)),
    );
    let drawn: Vec<(String, String, Value)> = read(&file, None, false)
        .entries
        .iter()
        .filter(|e| e.key.as_deref() == Some("assistant:8") || e.ts.is_none())
        .map(|e| (e.role.as_str().to_owned(), e.text.clone(), call_id(e)))
        .collect();
    let want = [
        ("assistant", "Two things.", Value::Null),
        ("ask", form, json!("k1")),
        (
            "ask",
            "<form><textarea name=\"why\"></textarea></form>",
            json!("k2"),
        ),
        ("tool", "bash: ls", json!("b1")),
        ("tool", "ask", json!("k3")),
        ("tool", "ask", json!("k4")),
        ("tool", "ask", json!("k5")),
        // The retired `inline_ask` is history: a plain tool line and its result.
        ("tool", "inline_ask", json!("k6")),
        ("result", "a.ts", json!("b1")),
        (
            "result",
            "Not shown: the form has no named control.",
            json!("k3"),
        ),
        ("result", "Shown to the user", json!("k6")),
    ]
    .map(|(r, t, c)| (r.to_owned(), t.to_owned(), c));
    assert_eq!(drawn, want);
}

#[test]
fn draws_the_main_sessions_ticket_cards_in_call_order_with_its_asks_and_hides_only_a_shown_cards_result()
 {
    let (_dir, file) = base_session();
    let call = |id: &str, name: &str, args: Value| json!({ "arguments": args, "id": id, "name": name, "type": "toolCall" });
    append(
        &file,
        &(line(&json!({
            "id": "c1",
            "message": {
                "content": [
                    { "text": "Two merged.", "type": "text" },
                    call("c-ready", "ticket_card", json!({ "kind": "ready", "slugs": ["process-footprint"] })),
                    call("c-ask", "ask", json!({ "html": "<form><input name=\"go\"></form>" })),
                    call("c-up", "ticket_card", json!({ "kind": "upgrade", "slugs": ["install-cats", "backup-host-key"] })),
                    call("c-two", "ticket_card", json!({ "kind": "merged", "slugs": ["a", "b"] })),
                ],
                "role": "assistant",
                "timestamp": 10,
            },
            "type": "message",
        })) + &result_line(
            "c-ready",
            "ticket_card",
            false,
            "Shown to the user as a card: ready: process-footprint.",
            11,
        ) + &result_line(
            "c-two",
            "ticket_card",
            true,
            "Not shown: a merged card names one slug: one call per slug.",
            11,
        )),
    );
    let drawn: Vec<Value> = read(&file, None, false)
        .entries
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("assistant:10") || k.contains(":c-"))
        })
        .map(|e| {
            let j = e.to_json();
            json!([
                j["role"],
                j["text"],
                call_id(e),
                j.get("card").cloned().unwrap_or(Value::Null)
            ])
        })
        .collect();
    assert_eq!(
        drawn,
        [
            json!(["assistant", "Two merged.", null, null]),
            json!(["card", "ready: process-footprint", "c-ready", { "kind": "ready", "slugs": ["process-footprint"] }]),
            json!(["ask", "<form><input name=\"go\"></form>", "c-ask", null]),
            json!(["card", "upgrade: install-cats, backup-host-key", "c-up", { "kind": "upgrade", "slugs": ["install-cats", "backup-host-key"] }]),
            json!(["tool", "ticket_card", "c-two", null]),
            json!([
                "result",
                "Not shown: a merged card names one slug: one call per slug.",
                "c-two",
                null
            ]),
        ]
    );
}

#[test]
fn leaves_harness_notices_out_unless_internal_keeps_a_stopped_turns_either_way() {
    let (_dir, file) = base_session();
    for (id, custom_type, content) in [
        ("w3", "async-result", "Background job bg_1 done"),
        ("w5", "advisor", "a nit"),
    ] {
        append(
            &file,
            &line(&json!({
                "content": content,
                "customType": custom_type,
                "display": true,
                "id": id,
                "timestamp": "2026-11-23T10:00:06.000Z",
                "type": "custom_message",
            })),
        );
    }
    append(
        &file,
        &line(&json!({
            "id": "a8",
            "message": { "content": [], "role": "assistant", "stopReason": "error", "timestamp": 8 },
            "type": "message",
        })),
    );
    let notices = |internal: bool| -> Vec<String> {
        read(&file, None, internal)
            .entries
            .into_iter()
            .filter(|e| e.role.as_str() == "notice")
            .map(|e| e.text)
            .collect()
    };
    assert_eq!(notices(false), ["error"]);
    assert_eq!(
        notices(true),
        [
            "check your mail",
            "Background job bg_1 done",
            "a nit",
            "error"
        ]
    );
    assert_eq!(read(&file, None, false).next, read(&file, None, true).next);
}

/// The agent's session line for `/skill:<name> <args>`: the skill's whole text, what the user typed in `details.args`, the
/// message's own `timestamp` (epoch ms) as the line's.
fn skill_line(id: &str, name: &str, args: &str, timestamp: u64) -> String {
    line(&json!({
        "attribution": "user",
        "content": format!("[IMPORTANT: User invoked the \"{name}\" skill; follow its instructions. Full skill below.]\n\n# {name}\n\nUser: {args}"),
        "customType": "skill-prompt",
        "details": { "args": args, "name": name, "prompt": format!("/skill:{name} {args}") },
        "display": true,
        "id": id,
        "timestamp": crate::date_parse::utc_iso(f64::from(u32::try_from(timestamp).unwrap()) / 1000.0),
        "type": "custom_message",
    }))
}

/// The agent's live frames of a skill invocation: a `custom` message's start and end.
fn skill_frames(id: &str, name: &str, args: &str, timestamp: u64) -> Vec<Value> {
    let m = json!({
        "attribution": "user",
        "content": format!("[IMPORTANT: User invoked the \"{name}\" skill.]\n\nUser: {args}"),
        "customType": "skill-prompt",
        "details": { "args": args, "name": name, "prompt": format!("/skill:{name} {args}") },
        "display": true,
        "role": "custom",
        "timestamp": timestamp,
    });
    vec![
        json!({ "message": m, "messageId": id, "type": "message_start" }),
        json!({ "message": m, "messageId": id, "type": "message_end" }),
    ]
}

#[test]
fn reads_a_skill_invocation_as_the_users_words_never_the_skills_text() {
    for internal in [false, true] {
        let (_dir, file) = base_session();
        append(&file, &skill_line("s1", "do", "I merged the PR", 7000));
        let entries = read(&file, None, internal).entries;
        let said = entries.last().unwrap().to_json();
        assert_eq!(
            said,
            json!({
                "at": 7000,
                "id": "s1",
                "key": "custom:7000",
                "ts": "1970-01-01T00:00:07Z",
                "role": "user",
                "text": "I merged the PR",
                "skill": "do",
            })
        );
        assert!(
            entries.iter().all(|e| !e.text.contains("IMPORTANT")),
            "{entries:?}"
        );
    }
}

#[test]
fn cuts_a_long_result_saying_how_long_it_was() {
    let (_dir, file) = base_session();
    let big = "x".repeat(RESULT_CUT + 5);
    append(
        &file,
        &line(&json!({
            "id": "a9",
            "message": {
                "content": [{ "text": big, "type": "text" }],
                "role": "toolResult",
                "timestamp": 9,
                "toolCallId": "c9",
            },
            "type": "message",
        })),
    );
    let t = read(&file, None, false);
    assert_eq!(
        t.entries.last().unwrap().text,
        format!("{}… ({} chars)", "x".repeat(RESULT_CUT), big.len())
    );
}

#[test]
fn after_its_own_next_returns_only_what_was_appended_since() {
    let (_dir, file) = base_session();
    let first = read(&file, None, false);
    append(
        &file,
        &line(&json!({
            "id": "a4",
            "message": { "content": [{ "text": "done", "type": "text" }], "role": "assistant" },
            "timestamp": "2026-11-23T10:00:05.000Z",
            "type": "message",
        })),
    );
    let second = read(&file, Some(&cursor(&first.next)), false);
    let texts: Vec<&str> = second.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["done"]);
    assert_eq!(second.reset, None);
}

#[test]
fn a_half_written_last_line_waits_for_the_next_read() {
    let (_dir, file) = base_session();
    let first = read(&file, None, false);
    append(
        &file,
        r#"{"id":"a5","type":"message","message":{"role":"user","content":"par"#,
    );
    let second = read(&file, Some(&cursor(&first.next)), false);
    assert_eq!(second.entries, []);
    assert_eq!(second.next, first.next);
}

#[test]
fn a_file_agent_has_not_written_yet_reads_as_an_empty_conversation_from_its_start() {
    let (dir, _file) = base_session();
    let absent = dir.path().join("absent.jsonl");
    let t = read(&absent, None, false);
    assert_eq!(
        serde_json::to_value(&t).unwrap(),
        json!({
            "entries": [], "next": "0:0:", "before": null, "reset": null, "above": 0, "lines": 0,
            "session": absent.to_str().unwrap(),
        })
    );
    assert_eq!(read(&absent, Some(&cursor("0:0:")), false).reset, None);
}

#[test]
fn a_file_gone_from_under_a_cursor_past_its_start_reads_empty_reset() {
    let (_dir, file) = base_session();
    let first = read(&file, None, false);
    fs::remove_file(&file).unwrap();
    let t = read(&file, Some(&cursor(&first.next)), false);
    assert_eq!(t.entries, []);
    assert_eq!(t.next, "0:0:");
    assert!(t.reset.is_some());
}

const HASH: &str = "5e46a566a0fb7c42476e38f3a508857f7e1d335f751ac1f8f2e7085da884388a";
const JPEG: &[u8] = b"jpeg bytes";

#[expect(
    clippy::needless_pass_by_value,
    reason = "json! borrows it; callers build the value inline"
)]
fn user(content: Value) -> Entry {
    obj(json!({ "content": content, "role": "user", "timestamp": 1000 }))
}

fn images_of(e: &TranscriptEntry) -> Value {
    e.to_json().get("images").cloned().unwrap_or(Value::Null)
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn carries_a_users_pictures_inline_ones_as_they_are_agents_blob_refs_read_back_from_its_store() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = dir.path().join("blobs");
    fs::create_dir(&blobs).unwrap();
    fs::write(blobs.join(HASH), JPEG).unwrap();
    let entries = message_entries(
        &user(json!([
            { "text": "look", "type": "text" },
            { "data": format!("blob:sha256:{HASH}"), "mimeType": "image/jpeg", "type": "image" },
            { "data": "aW5saW5l", "mimeType": "image/png", "type": "image" },
            { "data": format!("blob:sha256:{}", "0".repeat(64)), "mimeType": "image/png", "type": "image" },
            { "data": "blob:sha256:../../etc/passwd", "mimeType": "image/png", "type": "image" },
        ])),
        Some("a1"),
        None,
        &blobs,
    );
    assert_eq!(entries.len(), 1);
    let said = &entries[0];
    assert_eq!(
        (said.role.as_str(), said.text.as_str(), said.key.as_deref()),
        ("user", "look", Some("user:1000"))
    );
    // A picture whose bytes are gone, or whose ref is no hash, is left out.
    assert_eq!(
        images_of(said),
        json!([
            { "data": b64(JPEG), "mimeType": "image/jpeg" },
            { "data": "aW5saW5l", "mimeType": "image/png" },
        ])
    );
}

#[test]
fn draws_a_user_message_of_pictures_only_and_no_pictures_for_words_only() {
    let dir = tempfile::tempdir().unwrap();
    let only = message_entries(
        &user(json!([{ "data": "aW5saW5l", "mimeType": "image/png", "type": "image" }])),
        Some("a1"),
        None,
        dir.path(),
    );
    let drawn: Vec<Value> = only
        .iter()
        .map(|e| json!([e.role.as_str(), e.text, images_of(e)]))
        .collect();
    assert_eq!(
        drawn,
        [json!(["user", "", [{ "data": "aW5saW5l", "mimeType": "image/png" }]])]
    );
    let words = message_entries(
        &user(json!([{ "text": "hi", "type": "text" }])),
        Some("a1"),
        None,
        dir.path(),
    );
    assert_eq!(words.len(), 1);
    assert!(words[0].to_json().get("images").is_none());
    // Its live form drew one entry, which this one must replace, even with no picture left to show.
    let gone = message_entries(
        &user(
            json!([{ "data": format!("blob:sha256:{}", "0".repeat(64)), "mimeType": "image/png", "type": "image" }]),
        ),
        Some("a1"),
        None,
        dir.path(),
    );
    let drawn: Vec<Value> = gone
        .iter()
        .map(|e| json!([e.role.as_str(), e.text, e.to_json().get("images").is_some()]))
        .collect();
    assert_eq!(drawn, [json!(["user", "", false])]);
}

#[test]
fn reads_a_sessions_pictures_from_the_blob_store_beside_its_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("sessions").join("-code-x");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir(dir.path().join("blobs")).unwrap();
    fs::write(dir.path().join("blobs").join(HASH), JPEG).unwrap();
    let session = cwd.join("s.jsonl");
    fs::write(
        &session,
        line(&json!({
            "id": "p1",
            "message": { "content": [{ "data": format!("blob:sha256:{HASH}"), "mimeType": "image/jpeg", "type": "image" }], "role": "user", "timestamp": 1000 },
            "type": "message",
        })),
    )
    .unwrap();
    let images: Vec<Value> = read(&session, None, false)
        .entries
        .iter()
        .map(images_of)
        .collect();
    assert_eq!(
        images,
        [json!([{ "data": b64(JPEG), "mimeType": "image/jpeg" }])]
    );
}

#[test]
fn carries_a_tool_results_pictures_its_blob_refs_read_back_a_lost_one_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = dir.path().join("tool-blobs");
    fs::create_dir(&blobs).unwrap();
    fs::write(blobs.join(HASH), JPEG).unwrap();
    let result = |content: Value| {
        obj(
            json!({ "content": content, "role": "toolResult", "timestamp": 2000, "toolCallId": "c1", "toolName": "read" }),
        )
    };
    let read_one = message_entries(
        &result(json!([
            { "data": format!("blob:sha256:{HASH}"), "mimeType": "image/jpeg", "type": "image" },
            { "data": format!("blob:sha256:{}", "0".repeat(64)), "mimeType": "image/png", "type": "image" },
            { "text": "Read image file [image/jpeg]", "type": "text" },
        ])),
        Some("r1"),
        None,
        &blobs,
    );
    let e = &read_one[0];
    assert_eq!(
        json!([e.role.as_str(), e.text, images_of(e)]),
        json!(["result", "Read image file [image/jpeg]", [{ "data": b64(JPEG), "mimeType": "image/jpeg" }]])
    );
    let words = message_entries(
        &result(json!([{ "text": "ok", "type": "text" }])),
        Some("r2"),
        None,
        &blobs,
    );
    assert!(words[0].to_json().get("images").is_none());
}

/// An assistant message that searched the web twice (the second search failed) and answered in cited fragments: the
/// same message as `packages/core/src/chat/fold.test.ts`'s web search tests.
fn searched() -> Value {
    let citation = json!({
        "cited_text": "Tokio v1.54.1 Latest",
        "encrypted_index": "aWR4",
        "title": "Releases · tokio-rs/tokio",
        "type": "web_search_result_location",
        "url": "https://github.com/tokio-rs/tokio/releases",
    });
    json!({
        "content": [
            { "text": "Searching.", "type": "text" },
            { "id": "srvtoolu_1", "input": { "query": "latest tokio release" }, "name": "web_search", "type": "server_tool_use" },
            {
                "content": [
                    { "encrypted_content": "ZW5j", "page_age": "1 day ago", "title": "Releases · tokio-rs/tokio", "type": "web_search_result", "url": "https://github.com/tokio-rs/tokio/releases" },
                    { "encrypted_content": "ZW5jMg==", "title": "tokio - crates.io", "type": "web_search_result", "url": "https://crates.io/crates/tokio" },
                ],
                "tool_use_id": "srvtoolu_1",
                "type": "web_search_tool_result",
            },
            { "citations": [citation], "text": "Tokio 1.54.1", "type": "text" },
            { "citations": [citation], "text": " is the latest release.", "type": "text" },
            { "id": "srvtoolu_2", "input": { "query": "tokio lts" }, "name": "web_search", "type": "server_tool_use" },
            {
                "content": { "error_code": "max_uses_exceeded", "type": "web_search_tool_result_error" },
                "tool_use_id": "srvtoolu_2",
                "type": "web_search_tool_result",
            },
        ],
        "role": "assistant",
        "stopReason": "stop",
        "timestamp": 1000,
    })
}

fn searched_rows(entries: &[TranscriptEntry]) -> Vec<Value> {
    entries
        .iter()
        .map(|e| {
            json!([
                e.role.as_str(),
                e.text,
                e.call.as_ref().map(|c| [&c.id, &c.name]),
                e.error
            ])
        })
        .collect()
}

#[test]
fn draws_a_web_search_as_its_query_paired_with_its_numbered_pages_and_a_failed_one_as_failed() {
    let dir = tempfile::tempdir().unwrap();
    let expected = [
        json!([
            "assistant",
            "Searching.\nTokio 1.54.1 is the latest release.",
            null,
            null
        ]),
        json!([
            "tool",
            "web_search: latest tokio release",
            ["srvtoolu_1", "web_search"],
            null
        ]),
        json!([
            "result",
            "[1] Releases · tokio-rs/tokio\n    https://github.com/tokio-rs/tokio/releases\n[2] tokio - crates.io\n    https://crates.io/crates/tokio",
            ["srvtoolu_1", "web_search"],
            false
        ]),
        json!([
            "tool",
            "web_search: tokio lts",
            ["srvtoolu_2", "web_search"],
            null
        ]),
        json!([
            "result",
            "max_uses_exceeded",
            ["srvtoolu_2", "web_search"],
            true
        ]),
    ];
    let live = message_entries(&obj(searched()), None, None, dir.path());
    assert_eq!(searched_rows(&live), expected);
    // The persisted message draws the very same entries.
    let cwd = dir.path().join("sessions").join("-code-x");
    fs::create_dir_all(&cwd).unwrap();
    let session = cwd.join("s.jsonl");
    fs::write(
        &session,
        line(&json!({ "id": "a1", "message": searched(), "type": "message" })),
    )
    .unwrap();
    assert_eq!(
        searched_rows(&read(&session, None, false).entries),
        expected
    );
    // Without citations, a message's words keep their line breaks.
    let plain = message_entries(
        &obj(json!({
            "content": [{ "text": "one", "type": "text" }, { "citations": [], "text": "two", "type": "text" }],
            "role": "assistant",
            "timestamp": 1000,
        })),
        None,
        None,
        dir.path(),
    );
    assert_eq!(
        searched_rows(&plain),
        [json!(["assistant", "one\ntwo", null, null])]
    );
}

#[test]
fn a_cursor_round_trips_an_entry_id_with_a_colon_included() {
    let c = EntryCursor {
        offset: 120,
        line: 3,
        entry: Some("x:y".into()),
        held: 0,
    };
    assert_eq!(decode_cursor(&encode_cursor(&c)), Some(c));
    assert_eq!(
        decode_cursor(&encode_cursor(&EntryCursor::default())),
        Some(EntryCursor::default())
    );
}

#[test]
fn a_cursor_round_trips_the_entries_a_client_holds_of_the_line_after_it() {
    let c = EntryCursor {
        offset: 120,
        line: 3,
        entry: Some("x:y".into()),
        held: 2,
    };
    assert_eq!(encode_cursor(&c), "120:3.2:x:y");
    assert_eq!(decode_cursor(&encode_cursor(&c)), Some(c));
    assert_eq!(decode_cursor("120:3.0:x"), None);
}

#[test]
fn a_cursor_escapes_a_line_break_in_its_entry_id_so_an_sse_id_line_holds_it() {
    let c = EntryCursor {
        offset: 120,
        line: 3,
        entry: Some("a\nb\r%".into()),
        held: 0,
    };
    let text = encode_cursor(&c);
    assert_eq!(text, "120:3:a%0Ab%0D%25");
    assert_eq!(decode_cursor(&text), Some(c));
}

#[test]
fn a_cursor_refuses_anything_encode_cursor_cannot_have_written() {
    assert_eq!(decode_cursor("x:y"), None);
    assert_eq!(decode_cursor("12"), None);
    assert_eq!(decode_cursor("-1:0:"), None);
}

// -------------------------------------------------------------------------------------------------- events.test.ts

/// The `beforeEach` session: one header line.
fn events_session() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let session = dir.path().join("session.jsonl");
    fs::write(&session, line(&json!({ "type": "session", "version": 3 }))).unwrap();
    (dir, session)
}

/// The agent's session line for a message.
fn persist(session: &Path, id: &str, role: &str, timestamp: u64, text: &str) {
    append(
        session,
        &line(&json!({
            "id": id,
            "message": { "content": [{ "text": text, "type": "text" }], "role": role, "timestamp": timestamp },
            "timestamp": crate::date_parse::utc_iso(f64::from(u32::try_from(timestamp).unwrap()) / 1000.0),
            "type": "message",
        })),
    );
}

/// One message's frames as the agent sends them with delta updates.
fn message(id: &str, role: &str, timestamp: u64, text: &str) -> Vec<Value> {
    vec![
        json!({ "message": { "content": [], "role": role, "timestamp": timestamp }, "messageId": id, "type": "message_start" }),
        json!({
            "assistantMessageEvent": { "contentIndex": 0, "delta": text, "type": "text_delta" },
            "message": { "role": role },
            "messageId": id,
            "type": "message_update",
        }),
        json!({ "message": { "content": [{ "text": text, "type": "text" }], "role": role, "timestamp": timestamp }, "messageId": id, "type": "message_end" }),
    ]
}

/// TS `fakeWatch`: a host whose watch hands back `hello`, the tail's frames (numbered from 1; only those after
/// `resumed_after` when it resumed a cursor), then whatever the test emits live.
struct FakeWatch {
    rpc: FakeBackend,
    seq: u64,
}

impl FakeWatch {
    fn new(session: Option<&Path>, tail: Vec<Value>, resumed_after: Option<u64>) -> FakeWatch {
        let rpc = FakeBackend::default();
        let mut frames = vec![WatchFrame::Hello {
            pid: 9,
            busy: true,
            queue: Queue {
                steering: vec!["hurry".into()],
                follow_up: vec![],
            },
            session: session.map(|s| s.to_str().unwrap().to_owned()),
            resumed: resumed_after.is_some(),
        }];
        let count = u64::try_from(tail.len()).unwrap();
        for (seq, event) in (1..).zip(tail) {
            if resumed_after.is_none_or(|a| seq > a) {
                frames.push(WatchFrame::Event {
                    pid: 9,
                    seq,
                    event: event.as_object().unwrap().clone(),
                });
            }
        }
        rpc.0.lock().unwrap().frames = frames;
        FakeWatch { rpc, seq: count }
    }

    fn emit(&mut self, event: &Value) {
        self.seq += 1;
        self.rpc.emit(WatchFrame::Event {
            pid: 9,
            seq: self.seq,
            event: event.as_object().unwrap().clone(),
        });
    }

    fn reset(&self, reason: &str) {
        self.rpc.emit(WatchFrame::Reset {
            reason: reason.into(),
        });
    }

    async fn stream(&self, start: EventsFrom, internal: bool) -> Wire {
        let options = EventsOptions {
            internal_notices: internal,
            ..EventsOptions::default()
        };
        Wire::of(open_events(&self.rpc, "A", start, options).await.unwrap()).await
    }
}

/// A stream's SSE answer as the client reads it: one chunk of bytes at a time.
struct Wire(axum::body::Body);

impl Wire {
    async fn of(events: crate::api::events::EventSession) -> Wire {
        Wire(events.response().await.into_body())
    }

    /// The next chunk written; `None` once the stream ended.
    async fn recv(&mut self) -> Option<axum::body::Bytes> {
        use axum::body::HttpBody as _;
        loop {
            let frame =
                std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.0).poll_frame(cx)).await?;
            if let Ok(data) = frame.ok()?.into_data() {
                return Some(data);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Sse {
    event: String,
    id: Option<String>,
    data: Value,
}

/// The complete SSE messages in `text`; an incomplete trailing block is left for the next read.
fn parse(text: &str) -> Vec<Sse> {
    let mut blocks: Vec<&str> = text.split("\n\n").collect();
    if !text.ends_with("\n\n") {
        blocks.pop();
    }
    blocks
        .into_iter()
        .filter(|b| !b.is_empty() && !b.starts_with(':'))
        .map(|block| {
            let field = |name: &str| {
                block.lines().find_map(|l| {
                    l.strip_prefix(name)
                        .and_then(|rest| rest.strip_prefix(": "))
                        .map(str::to_owned)
                })
            };
            Sse {
                event: field("event").unwrap_or_default(),
                id: field("id"),
                data: serde_json::from_str(&field("data").unwrap_or("null".into())).unwrap(),
            }
        })
        .collect()
}

/// Read SSE messages until `count` arrived or the stream ended, then leave it.
async fn take(mut rx: Wire, count: usize) -> Vec<Sse> {
    let mut text = String::new();
    while parse(&text).len() < count {
        let Some(chunk) = rx.recv().await else { break };
        text.push_str(std::str::from_utf8(&chunk).unwrap());
    }
    parse(&text)
}

/// What a stream drew: `entry` texts and live `agent` message ids, in order.
fn drawn(frames: &[Sse]) -> Vec<String> {
    let s = |v: &Value| {
        v.as_str()
            .map_or_else(|| "undefined".to_owned(), str::to_owned)
    };
    frames
        .iter()
        .filter_map(|f| match f.event.as_str() {
            "entry" => Some(format!("entry {}", s(&f.data["text"]))),
            "agent" => {
                let id = if f.data.get("messageId").is_some() {
                    &f.data["messageId"]
                } else {
                    &f.data["toolCallId"]
                };
                Some(format!("{} {}", s(&f.data["type"]), s(id)))
            }
            "overlord" => Some(format!("overlord {}", s(&f.data["type"]))),
            _ => None,
        })
        .collect()
}

fn transcript_at(session: &Path, after: Option<&EntryCursor>) -> EntryCursor {
    cursor(&read(session, after, false).next)
}

/// The running turn as the session host's tail holds it: `m1` and `m2` ended (their `message_end` alone), a tool run
/// between them, `m3` still streaming, then a tool run after it.
fn turn_tail() -> Vec<Value> {
    let m1 = message("m1", "assistant", 2000, "persisted before C");
    let m2 = message("m2", "assistant", 3000, "persisted past C");
    let m3 = message("m3", "assistant", 4000, "streaming");
    vec![
        json!({ "type": "agent_start" }),
        m1[2].clone(),
        json!({ "toolCallId": "t1", "toolName": "bash", "type": "tool_execution_start" }),
        json!({ "toolCallId": "t1", "toolName": "bash", "type": "tool_execution_end" }),
        m2[2].clone(),
        m3[0].clone(),
        m3[1].clone(),
        json!({ "toolCallId": "t2", "toolName": "bash", "type": "tool_execution_start" }),
    ]
}

/// What a join or a resume reading the file from before `m2` draws of [`turn_tail`], then `m3`'s end streamed live:
/// `m2` once, as its entry; `m1`'s end, which the client skips itself (its transcript drew it, by the same key); `m3`
/// live with every delta.
const TURN_DRAWN: [&str; 10] = [
    "overlord hello",
    "entry persisted past C",
    "agent_start undefined",
    "message_end m1",
    "tool_execution_start t1",
    "tool_execution_end t1",
    "message_start m3",
    "message_update m3",
    "tool_execution_start t2",
    "message_end m3",
];

/// A session file holding `m1` (before the cursor it returns) and `m2` (after it).
fn turn_session() -> (TempDir, PathBuf, EntryCursor) {
    let (dir, session) = events_session();
    persist(&session, "e1", "user", 1000, "before the cursor");
    persist(&session, "e2", "assistant", 2000, "persisted before C");
    let c = transcript_at(&session, None);
    persist(&session, "e3", "assistant", 3000, "persisted past C");
    (dir, session, c)
}

#[tokio::test]
async fn a_join_mid_turn_sends_what_was_written_past_its_cursor_as_entries_and_streams_the_turn_with_its_deltas()
 {
    let (_dir, session, c) = turn_session();
    let mut w = FakeWatch::new(Some(&session), turn_tail(), None);
    let rx = w.stream(EventsFrom::Transcript(c.clone()), false).await;
    w.emit(&message("m3", "assistant", 4000, "streaming")[2]);
    let frames = take(rx, TURN_DRAWN.len()).await;
    assert_eq!(drawn(&frames), TURN_DRAWN);
    assert_eq!(
        frames[0].data,
        json!({ "busy": true, "pid": 9, "queue": { "steering": ["hurry"], "followUp": [] }, "type": "hello" })
    );
    assert_eq!(frames[1].data["key"], json!("assistant:3000"));
    let next = read(&session, Some(&c), false).next;
    assert_eq!(frames[1].id.as_deref(), Some(next.as_str()));
    // Each agent frame carries the file cursor the stream reached: a resume the tail cannot serve reads from there.
    assert_eq!(frames.last().unwrap().id, Some(format!("9.9/{next}")));
}

#[tokio::test]
async fn a_resume_the_tail_no_longer_serves_reads_the_file_from_its_ids_cursor_never_a_reset() {
    // The client drew up to m1 and resumes from an event of the turn before; the tail moved on since, and m2 was
    // persisted meanwhile.
    let (_dir, session, c) = turn_session();
    let mut w = FakeWatch::new(Some(&session), turn_tail(), None);
    let from = EventId {
        watch: WatchCursor { pid: 9, seq: 1 },
        file: Some(c.clone()),
    };
    let rx = w.stream(EventsFrom::Event(from), false).await;
    w.emit(&message("m3", "assistant", 4000, "streaming")[2]);
    let frames = take(rx, TURN_DRAWN.len()).await;
    assert_eq!(drawn(&frames), TURN_DRAWN);
    assert_eq!(w.rpc.calls(), [json!(["watch", "A", "9.1"])]);
    let next = read(&session, Some(&c), false).next;
    assert_eq!(frames.last().unwrap().id, Some(format!("9.9/{next}")));
}

#[tokio::test]
async fn a_resume_from_a_child_that_restarted_on_the_same_file_reads_it_from_the_ids_cursor() {
    // The id names child 8; the host now runs 9 on the same session file and its tail cannot resume 8's events.
    let (_dir, session, c) = turn_session();
    let w = FakeWatch::new(Some(&session), vec![json!({ "type": "agent_start" })], None);
    let from = EventId {
        watch: WatchCursor { pid: 8, seq: 40 },
        file: Some(c),
    };
    let frames = take(w.stream(EventsFrom::Event(from), false).await, 3).await;
    assert_eq!(
        drawn(&frames),
        [
            "overlord hello",
            "entry persisted past C",
            "agent_start undefined"
        ]
    );
}

#[tokio::test]
async fn a_resume_the_tail_serves_continues_from_the_event_keeping_its_file_cursor_and_reads_nothing()
 {
    let (_dir, session, c) = turn_session();
    let mut w = FakeWatch::new(Some(&session), turn_tail(), Some(6));
    let from = EventId {
        watch: WatchCursor { pid: 9, seq: 6 },
        file: Some(c.clone()),
    };
    let rx = w.stream(EventsFrom::Event(from), false).await;
    w.emit(&message("m3", "assistant", 4000, "streaming")[2]);
    let frames = take(rx, 4).await;
    // m2, persisted past the cursor, is not read again: the client drew it from the stream it resumes.
    assert_eq!(
        drawn(&frames),
        [
            "overlord hello",
            "message_update m3",
            "tool_execution_start t2",
            "message_end m3"
        ]
    );
    assert_eq!(frames[1].id, Some(format!("9.7/{}", encode_cursor(&c))));
}

#[tokio::test]
async fn a_resume_from_now_the_tail_no_longer_serves_is_a_reset_since_no_file_cursor_says_what_the_client_holds()
 {
    let (_dir, session) = events_session();
    let w = FakeWatch::new(Some(&session), vec![json!({ "type": "agent_start" })], None);
    let from = EventId {
        watch: WatchCursor { pid: 9, seq: 40 },
        file: None,
    };
    let frames = take(w.stream(EventsFrom::Event(from), false).await, 3).await;
    assert_eq!(drawn(&frames), ["overlord hello", "overlord reset"]);
    assert_eq!(
        frames[1].data["reason"],
        json!("the events after 9.40 are no longer kept: read the transcript again")
    );
}

#[tokio::test]
async fn a_resume_of_a_session_that_ended_is_refused_before_any_stream_opens() {
    let rpc = FakeBackend::default();
    rpc.0
        .lock()
        .unwrap()
        .refuse
        .insert("watch".to_owned(), "rpc A is not running".to_owned());
    let from = EventId {
        watch: WatchCursor { pid: 9, seq: 4 },
        file: Some(EntryCursor::default()),
    };
    let err = open_events(&rpc, "A", EventsFrom::Event(from), EventsOptions::default())
        .await
        .unwrap_err();
    assert!(err.message().contains("not running"), "{err}");
}

#[test]
fn an_event_id_reads_back_as_written_with_or_without_its_file_cursor_and_nothing_else_reads() {
    let watch = WatchCursor { pid: 9, seq: 13 };
    let file = cursor("120:3.1:e%3A7");
    for id in [
        EventId {
            watch,
            file: Some(file.clone()),
        },
        EventId { watch, file: None },
    ] {
        assert_eq!(decode_event_id(&encode_event_id(&id)), Some(id));
    }
    assert_eq!(
        encode_event_id(&EventId {
            watch,
            file: Some(file)
        }),
        "9.13/120:3.1:e:7"
    );
    for text in ["9.13/", "9.13/bogus", "/120:3:e", "9/120:3:e", "120:3:e"] {
        assert_eq!(decode_event_id(text), None, "{text}");
    }
}

#[tokio::test]
async fn drops_a_message_agent_wrote_before_its_end_reached_the_watch_whichever_came_first() {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    // The agent persisted m1 alongside its message_end: the file has it, the end frame comes later.
    persist(&session, "e1", "assistant", 5000, "written first");
    let m1 = message("m1", "assistant", 5000, "written first");
    let mut w = FakeWatch::new(Some(&session), m1[..2].to_vec(), None);
    let rx = w.stream(EventsFrom::Transcript(c), false).await;
    w.emit(&m1[2]);
    w.emit(&json!({ "type": "agent_end" }));
    let frames = take(rx, 3).await;
    // The turn's end comes after the persisted message: a live signal, kept.
    assert_eq!(
        drawn(&frames),
        [
            "overlord hello",
            "entry written first",
            "agent_end undefined"
        ]
    );
}

#[tokio::test]
async fn drops_the_deltas_of_a_message_already_streaming_when_the_watch_began_and_keeps_its_end() {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    let m1 = message("m1", "assistant", 6000, "midway");
    let mut w = FakeWatch::new(Some(&session), vec![m1[1].clone()], None);
    let rx = w.stream(EventsFrom::Transcript(c), false).await;
    w.emit(&m1[2]);
    let frames = take(rx, 2).await;
    assert_eq!(drawn(&frames), ["overlord hello", "message_end m1"]);
}

#[tokio::test]
async fn resumes_after_an_event_id_with_only_what_follows_it_and_passes_the_cursor_to_the_watch() {
    let (_dir, session) = events_session();
    let w = FakeWatch::new(
        Some(&session),
        message("m1", "assistant", 7000, "x"),
        Some(1),
    );
    let from = EventId {
        watch: WatchCursor { pid: 9, seq: 1 },
        file: None,
    };
    let rx = w.stream(EventsFrom::Event(from), false).await;
    let frames = take(rx, 3).await;
    assert_eq!(w.rpc.calls(), [json!(["watch", "A", "9.1"])]);
    let ids: Vec<Option<&str>> = frames.iter().map(|f| f.id.as_deref()).collect();
    assert_eq!(ids, [None, Some("9.2"), Some("9.3")]);
}

#[tokio::test]
async fn ends_with_a_reset_the_client_re_joins_on_when_the_watch_is_gone() {
    let (_dir, session) = events_session();
    let w = FakeWatch::new(Some(&session), vec![], None);
    let rx = w.stream(EventsFrom::Now, false).await;
    w.reset("the session's agent exited 1");
    let frames = take(rx, 3).await;
    let data: Vec<&Value> = frames.iter().map(|f| &f.data).collect();
    assert_eq!(
        data,
        [
            &json!({ "busy": true, "pid": 9, "queue": { "steering": ["hurry"], "followUp": [] }, "type": "hello" }),
            &json!({ "reason": "the session's agent exited 1", "type": "reset" }),
        ]
    );
}

#[tokio::test]
async fn asks_for_a_fresh_read_when_the_clients_cursor_no_longer_fits_the_file() {
    let (_dir, session) = events_session();
    persist(&session, "e1", "user", 1000, "one");
    let c = transcript_at(&session, None);
    fs::write(&session, "").unwrap(); // rewritten under the cursor
    let w = FakeWatch::new(Some(&session), vec![], None);
    let frames = take(w.stream(EventsFrom::Transcript(c), false).await, 3).await;
    assert_eq!(frames.last().unwrap().data["type"], json!("reset"));
}

#[tokio::test]
async fn streams_live_messages_to_a_fresh_session_whose_session_file_agent_has_not_written_yet() {
    let (_dir, session) = events_session();
    fs::remove_file(&session).unwrap();
    let mut w = FakeWatch::new(Some(&session), vec![], None);
    let rx = w
        .stream(EventsFrom::Transcript(EntryCursor::default()), false)
        .await;
    for event in message("m1", "user", 1000, "hi") {
        w.emit(&event);
    }
    let frames = take(rx, 4).await;
    assert_eq!(
        drawn(&frames),
        [
            "overlord hello",
            "message_start m1",
            "message_update m1",
            "message_end m1",
        ]
    );
}

#[tokio::test]
async fn asks_for_a_fresh_read_when_the_file_is_gone_from_under_a_cursor_past_its_start() {
    let (_dir, session) = events_session();
    persist(&session, "e1", "user", 1000, "one");
    let c = transcript_at(&session, None);
    fs::remove_file(&session).unwrap();
    let w = FakeWatch::new(Some(&session), vec![], None);
    let frames = take(w.stream(EventsFrom::Transcript(c), false).await, 3).await;
    assert_eq!(frames.last().unwrap().data["type"], json!("reset"));
}

#[tokio::test]
async fn sends_a_skill_invocation_the_file_holds_once_as_its_entry_never_again_live() {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    // The agent wrote the invocation alongside its message_end; the tail still holds its frames.
    append(&session, &skill_line("s1", "do", "I merged the PR", 7000));
    let tail = skill_frames("m1", "do", "I merged the PR", 7000);
    let mut w = FakeWatch::new(Some(&session), tail, None);
    let rx = w.stream(EventsFrom::Transcript(c), false).await;
    w.emit(&json!({ "type": "agent_end" }));
    let frames = take(rx, 3).await;
    assert_eq!(
        drawn(&frames),
        [
            "overlord hello",
            "entry I merged the PR",
            "agent_end undefined"
        ]
    );
    assert_eq!(frames[1].data["key"], json!("custom:7000"));
    assert_eq!(frames[1].data["skill"], json!("do"));
}

#[tokio::test]
async fn sends_a_harness_notice_neither_as_an_entry_nor_live_unless_internal_a_skill_or_irc_message_always()
 {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    append(
        &session,
        &line(
            &json!({ "content": "check your mail", "customType": "async-result", "display": true, "id": "w1", "type": "custom_message" }),
        ),
    );
    persist(&session, "e1", "assistant", 1000, "reply");
    // The agent's live frames of an injected message: a start and an end, no update.
    let injected = |id: &str, custom_type: &str, timestamp: u64| {
        let m = json!({ "content": custom_type, "customType": custom_type, "display": true, "role": "custom", "timestamp": timestamp });
        vec![
            json!({ "message": m, "messageId": id, "type": "message_start" }),
            json!({ "message": m, "messageId": id, "type": "message_end" }),
        ]
    };
    let run = |internal: bool| {
        let session = session.clone();
        let c = c.clone();
        let mut events = injected("m1", "async-result", 2000);
        events.extend(injected("m2", "skill-prompt", 3000));
        events.extend(injected("m3", "irc:incoming", 4000));
        events.push(json!({ "type": "agent_end" }));
        async move {
            let mut w = FakeWatch::new(Some(&session), vec![], None);
            let rx = w.stream(EventsFrom::Transcript(c), internal).await;
            for event in &events {
                w.emit(event);
            }
            take(rx, if internal { 10 } else { 7 }).await
        }
    };
    let hidden = run(false).await;
    assert_eq!(
        drawn(&hidden),
        [
            "overlord hello",
            "entry reply",
            "message_start m2",
            "message_end m2",
            "message_start m3",
            "message_end m3",
            "agent_end undefined",
        ]
    );
    let shown = run(true).await;
    assert_eq!(
        drawn(&shown),
        [
            "overlord hello",
            "entry check your mail",
            "entry reply",
            "message_start m1",
            "message_end m1",
            "message_start m2",
            "message_end m2",
            "message_start m3",
            "message_end m3",
            "agent_end undefined",
        ]
    );
    // The reply's frame id, which a client resumes from, does not depend on the setting.
    assert_eq!(hidden[1].id, shown[2].id);
}

#[test]
fn join_read_keys_and_gives_entries_only_past_the_cursor() {
    let (_dir, session) = events_session();
    persist(&session, "e1", "user", 1000, "one");
    let c = transcript_at(&session, None);
    persist(&session, "e2", "assistant", 2000, "two");
    let read = join_read(&session, &c, false).unwrap();
    assert_eq!(read.keys, ["assistant:2000"]);
    let texts: Vec<&str> = read.frames.iter().map(|f| f.entry.text.as_str()).collect();
    assert_eq!(texts, ["two"]);
}

/// A turn's thinking, text and tool call, then its result (`with_error`: the result says `isError: false`).
fn append_turn(session: &Path, with_error: bool) {
    let mut result = json!({
        "content": [{ "text": "12 pass", "type": "text" }],
        "role": "toolResult",
        "timestamp": 4000,
        "toolCallId": "c1",
        "toolName": "bash",
    });
    if with_error {
        result["isError"] = json!(false);
    }
    append(
        session,
        &(line(&json!({
            "id": "t1",
            "message": {
                "content": [
                    { "thinking": "check the tests", "type": "thinking" },
                    { "text": "running them", "type": "text" },
                    { "arguments": { "command": "bun test" }, "id": "c1", "name": "bash", "type": "toolCall" },
                ],
                "role": "assistant",
                "timestamp": 3000,
            },
            "timestamp": "1970-01-01T00:00:03.000Z",
            "type": "message",
        })) + &line(&json!({
            "id": "t2",
            "message": result,
            "timestamp": "1970-01-01T00:00:04.000Z",
            "type": "message",
        }))),
    );
}

#[test]
fn join_read_sends_a_turns_thinking_tool_call_and_result_as_the_very_entries_transcript_reads() {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    append_turn(&session, true);
    let frames: Vec<TranscriptEntry> = join_read(&session, &c, false)
        .unwrap()
        .frames
        .into_iter()
        .map(|f| f.entry)
        .collect();
    let drawn: Vec<Value> = frames
        .iter()
        .map(|e| json!([e.role.as_str(), e.text, e.key, call_id(e)]))
        .collect();
    assert_eq!(
        drawn,
        [
            json!(["thinking", "check the tests", "assistant:3000", null]),
            json!(["assistant", "running them", "assistant:3000", null]),
            json!(["tool", "bash: bun test", "assistant:3000", "c1"]),
            json!(["result", "12 pass", "toolResult:4000:c1", "c1"]),
        ]
    );
    // The same session read through /transcript gives the same entries, field for field.
    assert_eq!(frames, read(&session, Some(&c), false).entries);
}

#[test]
fn join_read_gives_each_entry_of_one_session_line_its_own_id_and_resumes_after_any_of_them() {
    let (_dir, session) = events_session();
    let c = transcript_at(&session, None);
    append_turn(&session, false);
    let frames = join_read(&session, &c, false).unwrap().frames;
    let ids: Vec<String> = frames.iter().map(|f| f.id.clone()).collect();
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        4
    );
    let texts = |from: &str| -> Vec<String> {
        join_read(&session, &cursor(from), false)
            .unwrap()
            .frames
            .into_iter()
            .map(|f| f.entry.text)
            .collect()
    };
    // A drop after each frame: the resume sends exactly the frames after it, never one twice or none lost.
    let resumed: Vec<Vec<String>> = ids.iter().map(|id| texts(id)).collect();
    assert_eq!(
        resumed,
        [
            vec!["running them", "bash: bun test", "12 pass"],
            vec!["bash: bun test", "12 pass"],
            vec!["12 pass"],
            vec![],
        ]
    );
    // The ids resume each other's ids: a second drop mid-record resumes as well.
    let second = cursor(&ids[0]);
    let again: Vec<String> = join_read(&session, &second, false)
        .unwrap()
        .frames
        .into_iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(again, ids[1..]);
    // /transcript reads past a mid-record id the same entries.
    let through: Vec<String> = read(&session, Some(&second), false)
        .entries
        .into_iter()
        .map(|e| e.text)
        .collect();
    assert_eq!(through, texts(&ids[0]));
}

#[tokio::test(start_paused = true)]
async fn ends_the_stream_at_the_first_heartbeat_after_its_session_is_gone_and_not_before() {
    let (_dir, session) = events_session();
    let w = FakeWatch::new(Some(&session), vec![], None);
    let live = Arc::new(AtomicBool::new(true));
    let beats = Arc::new(AtomicUsize::new(0));
    let alive = {
        let (live, beats) = (Arc::clone(&live), Arc::clone(&beats));
        Box::new(move || {
            beats.fetch_add(1, Ordering::SeqCst);
            live.load(Ordering::SeqCst)
        })
    };
    let options = EventsOptions {
        alive: Some(alive),
        heartbeat: Duration::from_millis(5),
        internal_notices: false,
    };
    let mut rx = Wire::of(
        open_events(&w.rpc, "A", EventsFrom::Now, options)
            .await
            .unwrap(),
    )
    .await;
    let mut pings = 0;
    while pings < 2 {
        let chunk = rx.recv().await.expect("still open");
        if chunk.starts_with(b": ping") {
            pings += 1;
        }
    }
    // Two heartbeats found the session live: the stream is still open.
    assert_eq!(beats.load(Ordering::SeqCst), 2);
    live.store(false, Ordering::SeqCst);
    while rx.recv().await.is_some() {}
    assert!(beats.load(Ordering::SeqCst) > 2);
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_ended_during_its_replay_ends_at_once() {
    let (_dir, session) = events_session();
    // The session file is gone from under the cursor: the replay's `hello` resets and ends the stream.
    fs::remove_file(&session).unwrap();
    let w = FakeWatch::new(Some(&session), vec![], None);
    let c = EntryCursor {
        offset: 40,
        line: 1,
        entry: None,
        held: 0,
    };
    let frames = take(w.stream(EventsFrom::Transcript(c), false).await, usize::MAX).await;
    assert_eq!(drawn(&frames), ["overlord hello", "overlord reset"]);
}

#[tokio::test]
async fn a_client_that_leaves_megabytes_unread_has_its_stream_ended() {
    let (_dir, session) = events_session();
    let big = "x".repeat(1 << 20);
    let tail: Vec<Value> = (0..20)
        .map(|n| json!({ "partialResult": big, "toolCallId": format!("c{n}"), "type": "tool_execution_update" }))
        .collect();
    let w = FakeWatch::new(Some(&session), tail, None);
    // The whole tail is queued before the client reads a byte.
    let frames = tokio::time::timeout(
        Duration::from_secs(20),
        take(w.stream(EventsFrom::Now, false).await, usize::MAX),
    )
    .await
    .expect("the stream ends instead of holding every frame");
    let agent = frames.iter().filter(|f| f.event == "agent").count();
    assert!((1..20).contains(&agent), "{agent} agent frames");
}

#[tokio::test(flavor = "current_thread")]
async fn a_join_reads_a_long_transcript_without_holding_up_the_runtime() {
    let (_dir, session) = events_session();
    let words = "w".repeat(1000);
    let mut text = String::new();
    for n in 0..3000_u64 {
        text.push_str(&line(&json!({
            "id": format!("e{n}"),
            "message": { "content": [{ "text": words, "type": "text" }], "role": "assistant", "timestamp": n + 1 },
            "type": "message",
        })));
    }
    append(&session, &text);
    let w = FakeWatch::new(Some(&session), vec![], None);
    let joining = Arc::new(AtomicBool::new(true));
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticker = {
        let (joining, ticks) = (Arc::clone(&joining), Arc::clone(&ticks));
        tokio::spawn(async move {
            while joining.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(1)).await;
                ticks.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    tokio::task::yield_now().await;
    let ran_before = ticks.load(Ordering::SeqCst);
    let rx = w
        .stream(EventsFrom::Transcript(EntryCursor::default()), false)
        .await;
    joining.store(false, Ordering::SeqCst);
    let ran_during = ticks.load(Ordering::SeqCst) - ran_before;
    ticker.await.unwrap();
    assert!(ran_during > 0, "the join held the only runtime thread");
    let frames = take(rx, 2).await;
    assert_eq!(
        drawn(&frames),
        ["overlord hello".to_owned(), format!("entry {words}")]
    );
}

// ---------------------------------------------------------------------------------------- server.test.ts (routes)

/// A session file under the world, holding `user: go` and `assistant: going`.
fn cid_session(f: &Fixture) -> String {
    let file = f.world.root().join("cid.jsonl");
    fs::write(
        &file,
        line(&json!({ "id": "1", "message": { "content": "go", "role": "user", "timestamp": 1 }, "type": "message" }))
            + &line(&json!({ "id": "2", "message": { "content": [{ "text": "going", "type": "text" }], "role": "assistant", "timestamp": 2 }, "type": "message" })),
    )
    .unwrap();
    file.to_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_rpc_sessions_transcript_reads_from_its_live_session() {
    let f = Fixture::new();
    let file = cid_session(&f);
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".into(), Some(running(&file)));
    let api = app(f.deps());
    let t = get(&api, "/api/sessions/Ann/transcript").await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text);
    let t = t.json();
    let drawn: Vec<Value> = t["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| json!([e["role"], e["text"]]))
        .collect();
    assert_eq!(
        drawn,
        [json!(["user", "go"]), json!(["assistant", "going"])]
    );
    assert_eq!(t["session"], json!(file));
    let next = t["next"].as_str().unwrap();
    let again = get(&api, &format!("/api/sessions/Ann/transcript?after={next}")).await;
    assert_eq!(again.json()["entries"], json!([]));
    let junk = get(&api, "/api/sessions/Ann/transcript?after=junk").await;
    assert_eq!(junk.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        junk.error(),
        "✖ after is not a cursor this API handed out\n  → at after"
    );
}

/// The texts `/api/sessions/Ann/transcript` draws, once it draws `count` of them (at most 5 s).
async fn transcript_once(api: &axum::Router, count: usize) -> Value {
    for _ in 0..5_000 {
        let t = get(api, "/api/sessions/Ann/transcript").await;
        if t.status == StatusCode::OK && t.json()["entries"].as_array().map(Vec::len) == Some(count)
        {
            return t.json();
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("the transcript never drew {count} entries");
}

/// A session that runs on a node: its session file is on the node, and the panel reads the central's copy of it, fed
/// over the node's uplink as the file grows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_sessions_transcript_reaches_the_panel_over_its_uplink_and_follows_it_as_it_grows() {
    use crate::rpc::remote::fake_node::{FakeCaps, link_fake_node_on};
    const LAPTOP: &str = "laptop-work-fpwffdbk";
    let f = Fixture::new();
    let copies = TempDir::new().unwrap();
    let links = crate::node::link::Links::new(
        Arc::new(overlord_core::FixedClock::new(api_support::T0)),
        Arc::new(std::sync::Mutex::new(f.open_db())),
        copies.path().to_owned(),
        Arc::new(crate::node::channel::CentralKey::generate().unwrap()),
    )
    .unwrap();
    let node = link_fake_node_on(
        Arc::clone(&links),
        Arc::new(std::sync::Mutex::new(f.open_db())),
        LAPTOP,
        &[],
        FakeCaps::FULL,
    )
    .await;
    let on_node = node
        .sessions
        .path()
        .join("-.overlord-home-folders-ann")
        .join("2026_ann.jsonl");
    fs::create_dir_all(on_node.parent().unwrap()).unwrap();
    fs::write(
        &on_node,
        line(&json!({ "id": "1", "message": { "content": "go", "role": "user", "timestamp": 1 }, "type": "message" }))
            + &line(&json!({ "id": "2", "message": { "content": [{ "text": "going", "type": "text" }], "role": "assistant", "timestamp": 2 }, "type": "message" })),
    )
    .unwrap();

    let routed: Arc<dyn crate::rpc::Backend> = Arc::new(crate::rpc::remote::Routed::new(
        Arc::new(f.rpc.clone()),
        Arc::clone(&links),
    ));
    routed.place("Ann", LAPTOP, "folders/ann").await.unwrap();
    let mut spec = overlord_node_proto::session::SpawnSpec::blank("Ann");
    spec.env = crate::bind::session_layer("Ann", None, false, "/test/w", "ovl_a_test");
    spec.restore = Some(on_node.to_string_lossy().into_owned());
    routed.start(&spec).await.unwrap();
    let api = app(crate::api::ApiDeps::new(
        f.swarm(api_support::T0),
        Arc::clone(&routed),
        TOKEN,
        Arc::clone(&links),
    ));

    let t = transcript_once(&api, 2).await;
    assert_eq!(drawn_texts(&t), ["go", "going"]);
    let copy = t["session"].as_str().unwrap();
    assert!(
        copy.starts_with(copies.path().to_str().unwrap()),
        "the panel reads the central's copy, not a path on the node: {copy}"
    );
    append(
        &on_node,
        &line(
            &json!({ "id": "3", "message": { "content": "more", "role": "user", "timestamp": 3 }, "type": "message" }),
        ),
    );
    let t = transcript_once(&api, 3).await;
    assert_eq!(drawn_texts(&t), ["go", "going", "more"]);
    // The session's status names the copy too: what the snapshot records, and the watcher reads.
    let status = routed.status("Ann").await.unwrap().status.unwrap();
    assert_eq!(status.session.as_deref(), Some(copy));
}

/// A conversation longer than three first windows: the root `u0`, an answer `x1` the agent left (written first), then
/// the kept branch `m1` … `mN` from `u0`, each line about 2 KB.
fn long_forked_session(f: &Fixture) -> (String, usize) {
    let pad = "x".repeat(2_000);
    let message = |id: &str, parent: Option<&str>| {
        line(&json!({
            "id": id, "parentId": parent, "type": "message",
            "message": { "content": format!("{id} {pad}"), "role": "user", "timestamp": 1 },
        }))
    };
    let count = usize::try_from(3 * crate::session_files::cursor::FIRST_WINDOW).unwrap() / 2_000;
    let mut text = message("u0", None) + &message("x1", Some("u0"));
    for i in 1..=count {
        let parent = if i == 1 {
            "u0".to_owned()
        } else {
            format!("m{}", i - 1)
        };
        text += &message(&format!("m{i}"), Some(&parent));
    }
    let file = f.world.root().join("long.jsonl");
    fs::write(&file, text).unwrap();
    (file.to_str().unwrap().to_owned(), count)
}

fn drawn_ids(transcript: &Value) -> Vec<String> {
    drawn_texts(transcript)
        .iter()
        .map(|t| t.split(' ').next().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_long_transcript_reads_its_latest_page_then_each_page_above_to_its_first_message_on_its_branch()
 {
    let f = Fixture::new();
    let (file, count) = long_forked_session(&f);
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".into(), Some(running(&file)));
    let api = app(f.deps());
    let latest = get(&api, "/api/sessions/Ann/transcript").await;
    assert_eq!(latest.status, StatusCode::OK, "{}", latest.text);
    let latest = latest.json();
    let lines = u64::try_from(count + 2).unwrap();
    assert_eq!(latest["lines"], json!(lines));
    assert!(latest["above"].as_u64().unwrap() > 0);
    let mut drawn = drawn_ids(&latest);
    assert_eq!(drawn.last().unwrap(), &format!("m{count}"));
    let mut page = latest;
    let mut pages = 1;
    while let Some(before) = page["before"].as_str() {
        let above = get(
            &api,
            &format!("/api/sessions/Ann/transcript?before={before}"),
        )
        .await;
        assert_eq!(above.status, StatusCode::OK, "{}", above.text);
        page = above.json();
        assert_eq!(page["reset"], json!(null));
        drawn.splice(0..0, drawn_ids(&page));
        pages += 1;
    }
    assert_eq!(page["above"], json!(0));
    assert!(pages >= 3, "{pages} pages");
    let kept: Vec<String> = std::iter::once("u0".to_owned())
        .chain((1..=count).map(|i| format!("m{i}")))
        .collect();
    assert_eq!(drawn, kept);
    // What came since the latest read continues it, with no page above.
    let next = get(&api, "/api/sessions/Ann/transcript").await.json()["next"]
        .as_str()
        .unwrap()
        .to_owned();
    let since = get(&api, &format!("/api/sessions/Ann/transcript?after={next}"))
        .await
        .json();
    assert_eq!(since["entries"], json!([]));
    assert_eq!(since["before"], json!(null));
    assert_eq!(since["lines"], json!(lines));
}

#[tokio::test]
async fn a_transcript_read_refuses_a_before_it_did_not_hand_out_or_given_with_after() {
    let f = Fixture::new();
    let file = cid_session(&f);
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".into(), Some(running(&file)));
    let api = app(f.deps());
    let junk = get(&api, "/api/sessions/Ann/transcript?before=junk").await;
    assert_eq!(junk.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        junk.error(),
        "✖ before is not a cursor this API handed out\n  → at before"
    );
    let both = get(
        &api,
        "/api/sessions/Ann/transcript?before=10:1:1&after=10:1:1",
    )
    .await;
    assert_eq!(both.status, StatusCode::BAD_REQUEST);
    assert_eq!(both.error(), "✖ before and after cannot be given together");
    // A `before` inside a line the file now holds no longer fits: nothing is read, and the answer says why.
    let inside = get(&api, "/api/sessions/Ann/transcript?before=3:0:")
        .await
        .json();
    assert_eq!(inside["entries"], json!([]));
    assert_eq!(inside["reset"], json!("byte 3 does not start a line"));
}

#[tokio::test]
async fn a_stopped_sessions_transcript_reads_from_its_recorded_session() {
    let f = Fixture::new();
    let file = cid_session(&f);
    set_session_file(&f.open_db(), KEY, "Ann", Some(&file)).unwrap();
    let api = app(f.deps());
    let t = get(&api, &format!("/api/sessions/Ann/transcript?project={KEY}")).await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text);
    assert_eq!(t.json()["entries"].as_array().unwrap().len(), 2);
}

/// A conversation with two branches: `u1 a1 u2 a2` and, from `a1`, `u3 a3` (the later one, so the file's last leaf).
fn forked_session(f: &Fixture) -> String {
    let message = |id: &str, parent: Option<&str>, role: &str, text: &str, at: u64| {
        let content = if role == "user" {
            json!(text)
        } else {
            json!([{ "text": text, "type": "text" }])
        };
        line(&json!({
            "id": id, "parentId": parent, "type": "message",
            "message": { "content": content, "role": role, "timestamp": at },
        }))
    };
    let file = f.world.root().join("forked.jsonl");
    fs::write(
        &file,
        message("u1", None, "user", "one", 1)
            + &message("a1", Some("u1"), "assistant", "first answer", 2)
            + &message("u2", Some("a1"), "user", "two", 3)
            + &message("a2", Some("u2"), "assistant", "abandoned answer", 4)
            + &message("u3", Some("a1"), "user", "three", 5)
            + &message("a3", Some("u3"), "assistant", "kept answer", 6),
    )
    .unwrap();
    file.to_str().unwrap().to_owned()
}

fn drawn_texts(transcript: &Value) -> Vec<String> {
    transcript["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_rewound_sessions_transcript_stops_at_the_message_the_agent_went_back_to() {
    let f = Fixture::new();
    let file = forked_session(&f);
    {
        let mut rpc = f.rpc.0.lock().unwrap();
        rpc.children.insert("Ann".into(), Some(running(&file)));
        // The agent went back to `a1` after `a3`: its leaf moved without a line written.
        rpc.commands.insert(
            "get_entries".into(),
            json!({ "entries": [], "leafId": "a1" }),
        );
    }
    let api = app(f.deps());
    let t = get(&api, "/api/sessions/Ann/transcript").await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text);
    assert_eq!(drawn_texts(&t.json()), ["one", "first answer"]);
}

#[tokio::test]
async fn a_session_rewound_before_its_first_message_has_an_empty_transcript() {
    let f = Fixture::new();
    let file = forked_session(&f);
    {
        let mut rpc = f.rpc.0.lock().unwrap();
        rpc.children.insert("Ann".into(), Some(running(&file)));
        rpc.commands.insert(
            "get_entries".into(),
            json!({ "entries": [], "leafId": null }),
        );
    }
    let api = app(f.deps());
    let t = get(&api, "/api/sessions/Ann/transcript").await;
    assert_eq!(drawn_texts(&t.json()), Vec::<String>::new());
}

#[tokio::test]
async fn a_message_after_a_rewind_continues_from_the_message_the_agent_went_back_to() {
    let f = Fixture::new();
    let file = forked_session(&f);
    {
        let mut rpc = f.rpc.0.lock().unwrap();
        rpc.children.insert("Ann".into(), Some(running(&file)));
        // The agent went back to `a1`; its next message, not written yet, hangs from it.
        rpc.commands.insert(
            "get_entries".into(),
            json!({ "entries": [{ "id": "u4", "parentId": "a1", "type": "message" }], "leafId": "u4" }),
        );
    }
    let api = app(f.deps());
    let t = get(&api, "/api/sessions/Ann/transcript").await;
    assert_eq!(drawn_texts(&t.json()), ["one", "first answer"]);
}

#[tokio::test]
async fn a_stopped_sessions_transcript_follows_the_leaf_its_file_ends_on() {
    let f = Fixture::new();
    let file = forked_session(&f);
    set_session_file(&f.open_db(), KEY, "Ann", Some(&file)).unwrap();
    let api = app(f.deps());
    let t = get(&api, &format!("/api/sessions/Ann/transcript?project={KEY}")).await;
    assert_eq!(
        drawn_texts(&t.json()),
        ["one", "first answer", "three", "kept answer"]
    );
}

#[test]
fn a_leaf_before_the_tail_window_reads_the_whole_file_to_find_its_branch() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("long.jsonl");
    let message = |id: &str, parent: Option<&str>, role: &str, text: &str| {
        line(&json!({
            "id": id, "parentId": parent, "type": "message",
            "message": { "content": text, "role": role, "timestamp": 1 },
        }))
    };
    let filler = "x".repeat(300_000);
    let mut text =
        message("u1", None, "user", "first") + &message("u2", Some("u1"), "user", "second");
    let mut parent = "u2".to_owned();
    for i in 0..5 {
        let id = format!("f{i}");
        text += &message(&id, Some(&parent), "user", &filler);
        parent = id;
    }
    fs::write(&file, text).unwrap();
    let live = crate::api::session_tree::LiveBranch {
        leaf: Some("u1".into()),
        held: Vec::new(),
    };
    let path = file.to_str().unwrap();
    let read = crate::api::transcript::read_transcript_file(path, None);
    let t = crate::api::transcript::transcript_of(path, None, false, read, Some(&live));
    let texts: Vec<&str> = t.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["first"]);
}

#[tokio::test]
async fn an_unknown_session_and_one_with_no_session_file_are_404() {
    let f = Fixture::new();
    let api = app(f.deps());
    let nobody = get(&api, "/api/sessions/Nobody/transcript").await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    assert_eq!(nobody.error(), "no session 'Nobody'");
    let bob = get(&api, "/api/sessions/Bob/transcript").await;
    assert_eq!(bob.status, StatusCode::NOT_FOUND);
    assert_eq!(bob.error(), "no session recorded for 'Bob'");
}

#[tokio::test]
async fn events_need_the_token_and_a_valid_cursor() {
    let f = Fixture::new();
    let api = app(f.deps());
    let open = send(
        &api,
        Method::GET,
        "/api/sessions/Ann/events",
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(open.status, StatusCode::UNAUTHORIZED);
    let bogus = get(&api, "/api/sessions/Ann/events?after=bogus").await;
    assert_eq!(bogus.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        bogus.error(),
        "✖ after is neither a transcript cursor nor an event id this API handed out\n  → at after"
    );
    let nobody = get(&api, "/api/sessions/Nobody/events").await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    assert_eq!(nobody.error(), "no session 'Nobody'");
    // Nothing was watched.
    assert_eq!(f.rpc.calls(), Vec::<Value>::new());
}

#[tokio::test]
async fn events_answer_the_hosts_refusal_409_before_any_stream() {
    let f = Fixture::new();
    f.rpc
        .0
        .lock()
        .unwrap()
        .refuse
        .insert("watch".into(), "overlordd runs no child for Ann".into());
    let res = get(&app(f.deps()), "/api/sessions/Ann/events").await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.error(), "overlordd runs no child for Ann");
}

/// A bearer GET with a `Last-Event-ID`, read to its end.
async fn get_resuming(api: &axum::Router, path: &str, last: &str) -> (StatusCode, String, String) {
    let mut req = Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("last-event-id", last)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    let res = api.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let kind = res
        .headers()
        .get("content-type")
        .map_or_default(|v| v.to_str().unwrap().to_owned());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, kind, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn events_stream_as_sse_and_last_event_id_wins_over_after() {
    let f = Fixture::new();
    f.rpc.0.lock().unwrap().frames = vec![
        WatchFrame::Hello {
            pid: 9,
            busy: false,
            queue: Queue::default(),
            session: None,
            resumed: true,
        },
        WatchFrame::Event {
            pid: 9,
            seq: 2,
            event: json!({ "type": "agent_end" }).as_object().unwrap().clone(),
        },
        WatchFrame::Reset {
            reason: "the session's agent exited 1".into(),
        },
    ];
    let api = app(f.deps());
    let (status, kind, body) =
        get_resuming(&api, "/api/sessions/Ann/events?after=0:0:", "9.1/12:1:e1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kind, "text/event-stream");
    assert_eq!(f.rpc.calls(), [json!(["watch", "Ann", "9.1"])]);
    assert_eq!(
        body,
        "event: overlord\ndata: {\"busy\":false,\"pid\":9,\"queue\":{\"steering\":[],\"followUp\":[]},\"type\":\"hello\"}\n\n\
         id: 9.2/12:1:e1\nevent: agent\ndata: {\"type\":\"agent_end\"}\n\n\
         event: overlord\ndata: {\"reason\":\"the session's agent exited 1\",\"type\":\"reset\"}\n\n"
    );
    let (status, _, body) = get_resuming(&api, "/api/sessions/Ann/events", "bogus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body.contains("after is neither a transcript cursor nor an event id this API handed out"),
        "{body}"
    );
}

/// The rows `packages/core/src/chat/message-entries.test.ts` checks the web's copy of the mapping against.
#[test]
fn message_entries_draws_every_row_of_the_fixture_the_web_client_shares() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../../tests/fixtures/message-entries.json")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    assert_ne!(rows.len(), 0);
    for row in rows {
        let drawn: Vec<Value> =
            message_entries(&obj(row["message"].clone()), None, None, dir.path())
                .iter()
                .map(|entry| {
                    let Value::Object(mut entry) = entry.to_json() else {
                        panic!("an entry is an object")
                    };
                    for key in ["at", "id", "ts"] {
                        entry.remove(key);
                    }
                    Value::Object(entry)
                })
                .collect();
        assert_eq!(
            drawn,
            row["entries"].as_array().unwrap().clone(),
            "{}",
            row["name"]
        );
    }
}
