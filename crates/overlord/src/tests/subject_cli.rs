//! `overlord subject` in process, in a world with the fake session host (layer 10). Translates the subject
//! cases of the TS CLI suite that the light model keeps ("round-trip init, session, subject": add, list, show;
//! "set-level carries the criticity scale"), the holder check of `subject note`, and the new `subject close`: the user's
//! shell, the main session and the holder close, anyone else is refused, a closed ticket never reopens, and the close tells
//! the main session. Left out: `ship`, `set-state`, `table`/`panel-read` (12b), the dispatch/spawn/reassign gates (12a).
//!
//! `Ann`'s, `Q`'s and `Bob`'s children are this test process, the process every CLI runs in.

use crate::tests::verb_support;

use std::sync::{Arc, Mutex};

use crate::rpc::fake::{FakeHost, FakeRpc};
use overlord_testkit::World;
use serde_json::Value;

const KEY: &str = "/test/subjects";

/// Fields drop in order: the host before the world's dir that holds its socket.
struct Suite {
    _host: verb_support::Hosted,
    world: World,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
    }

    fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or_default().to_owned()
    }
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for session in ["Ann", "Bob", "Q"] {
            rpc.child(session).pid = std::process::id();
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        let s = Suite { _host: host, world };
        assert_eq!(s.user(&["init", "--project", KEY, "--main", "Q"]).code, 0);
        for name in ["Ann", "Bob"] {
            assert_eq!(
                s.user(&[
                    "session",
                    "add",
                    "--profile",
                    "worker",
                    "--project",
                    KEY,
                    "--name",
                    name
                ])
                .code,
                0
            );
        }
        s
    }

    fn run_as(&self, session: &str, args: &[&str]) -> Ran {
        let out = verb_support::Cli::new(&self.world)
            .args(args)
            .env("OVERLORD_SESSION", session)
            .env("OVERLORD_KEY", KEY)
            .run();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }

    /// From the user's shell: no spawn-time name.
    fn user(&self, args: &[&str]) -> Ran {
        self.run_as("", args)
    }

    fn subject(verb: &str, rest: &[&str]) -> Vec<String> {
        let mut args = vec![
            "subject".to_owned(),
            verb.to_owned(),
            "--project".to_owned(),
            KEY.to_owned(),
        ];
        args.extend(rest.iter().map(|a| (*a).to_owned()));
        args
    }

    fn user_subject(&self, verb: &str, rest: &[&str]) -> Ran {
        let args = Suite::subject(verb, rest);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.user(&refs)
    }

    fn as_subject(&self, session: &str, verb: &str, rest: &[&str]) -> Ran {
        let args = Suite::subject(verb, rest);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_as(session, &refs)
    }
}

#[test]
fn add_list_and_show_round_trip_the_light_ticket() {
    let s = Suite::new();
    let added = s.user_subject(
        "add",
        &["--slug", "s1", "--title", "First", "--session", "Ann"],
    );
    assert_eq!(added.code, 0, "{}{}", added.out, added.err);
    let t = added.json();
    assert_eq!(
        (
            t["slug"].as_str(),
            t["session"].as_str(),
            t["closed"].clone()
        ),
        (Some("s1"), Some("Ann"), Value::Null)
    );
    assert!(t.get("state").is_none());
    s.user_subject("add", &["--slug", "s2"]);
    let list = s.user_subject("list", &[]).json();
    let slugs: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["s1", "s2"]);
    let shown = s.user_subject("show", &["--slug", "s1"]).json();
    assert_eq!(
        (shown["waits"].clone(), shown["notes"].clone()),
        (Value::Array(vec![]), Value::Array(vec![]))
    );
    assert_eq!(
        s.user_subject("show", &["--slug", "nope"]).error(),
        "no subject 'nope' in workspace '/test/subjects'"
    );
}

#[test]
fn set_level_carries_the_scale_and_deallocate_keeps_it_open() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    assert_eq!(
        s.user_subject("set-level", &["--slug", "s1", "--level", "HIGH"])
            .json()["level"],
        "HIGH"
    );
    let bad = s.user_subject("set-level", &["--slug", "s1", "--level", "URGENT"]);
    assert_eq!(bad.code, 2, "{}", bad.err);
    let t = s.user_subject("deallocate", &["--slug", "s1"]).json();
    assert_eq!(
        (t["session"].clone(), t["closed"].clone()),
        (Value::Null, Value::Null)
    );
}

#[test]
fn only_its_holder_notes_a_ticket() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    assert_eq!(
        s.as_subject("Bob", "note", &["--slug", "s1", "--text", "x"])
            .error(),
        "s1 is Ann's ticket, not Bob's: only its session notes it"
    );
    let noted = s
        .as_subject(
            "Ann",
            "note",
            &["--slug", "s1", "--text", "checked\nthe rest"],
        )
        .json();
    let keys: Vec<&str> = noted
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["session", "at", "text", "slug"]);
    let shown = s.user_subject("show", &["--slug", "s1"]).json();
    assert_eq!(shown["notes"][0]["text"], "checked\nthe rest");
}

#[test]
fn user_the_main_and_the_holder_close_and_anyone_else_is_refused() {
    let s = Suite::new();
    for slug in ["a", "b", "c", "d"] {
        s.user_subject("add", &["--slug", slug, "--session", "Ann"]);
    }
    assert_eq!(
        s.as_subject("Bob", "close", &["--slug", "a"]).error(),
        "only Q, this workspace's main session, or Ann, its session, closes a (you are Bob): message the main session (`write` to its `agent://<pid>`)"
    );
    let by_user = s.user_subject("close", &["--slug", "a"]);
    assert_eq!(by_user.code, 0, "{}{}", by_user.out, by_user.err);
    assert!(by_user.json()["closed"].is_string());
    assert_eq!(s.as_subject("Q", "close", &["--slug", "b"]).code, 0);
    let by_holder = s.as_subject(
        "Ann",
        "close",
        &["--slug", "c", "--note", "done and checked"],
    );
    assert_eq!(by_holder.code, 0, "{}{}", by_holder.out, by_holder.err);
    assert_eq!(
        s.user_subject("close", &["--slug", "c"]).error(),
        "c is already closed: a closed ticket never reopens; dispatch a new one"
    );
    assert_eq!(
        s.user_subject("deallocate", &["--slug", "c"]).error(),
        "c is closed: a closed ticket never reopens; dispatch a new one"
    );
    let shown = s.user_subject("show", &["--slug", "c"]).json();
    assert_eq!(shown["notes"][0]["text"], "done and checked");
}

#[test]
fn rm_is_refused_while_the_holder_has_it_open() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    assert_eq!(
        s.user_subject("rm", &["--slug", "s1"]).error(),
        "s1 is Ann's open ticket: deallocate or close it first"
    );
    s.user_subject("close", &["--slug", "s1"]);
    assert_eq!(
        s.user_subject("rm", &["--slug", "s1"]).json()["removed"],
        "s1"
    );
}

#[test]
fn user_the_main_and_the_holder_retitle_a_ticket_and_anyone_else_is_refused() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let retitle = |who: Option<&str>, title: &str| {
        let rest = ["--slug", "s1", "--title", title];
        match who {
            Some(session) => s.as_subject(session, "set-title", &rest),
            None => s.user_subject("set-title", &rest),
        }
    };
    let refused = retitle(Some("Bob"), "Hijacked");
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert_eq!(
        refused.error(),
        "s1 is not Bob's ticket: only its session, the main session or the user retitles it"
    );
    for (who, title) in [
        (Some("Ann"), "By holder"),
        (Some("Q"), "By main"),
        (None, "By the user"),
    ] {
        let ran = retitle(who, title);
        assert_eq!(ran.code, 0, "{who:?}: {}{}", ran.out, ran.err);
        assert_eq!(ran.json()["title"], title);
    }
}

#[test]
fn a_title_over_the_limit_is_refused_with_the_limit_and_the_body_as_the_place_for_detail() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let long = "Let Overlord set its own secret settings through the config tool, behind per-change authorization";
    let refused = s.user_subject("set-title", &["--slug", "s1", "--title", long]);
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert_eq!(
        refused.error(),
        "--title is 97 characters, the limit is 60 (aim for 40): name the thing in a few words and move the detail to the body"
    );
    let kept = "x".repeat(60);
    let ran = s.user_subject("set-title", &["--slug", "s1", "--title", &kept]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
}

#[test]
fn a_session_clears_only_its_own_wait_unless_it_is_the_main_session() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let refused = s.as_subject(
        "Bob",
        "wait",
        &["--slug", "s1", "--session", "Ann", "--clear"],
    );
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert_eq!(
        refused.error(),
        "Bob sets only its own wait: only the main session or the user sets Ann's"
    );
    for who in ["Ann", "Q"] {
        let ran = s.as_subject(
            who,
            "wait",
            &["--slug", "s1", "--session", "Ann", "--clear"],
        );
        assert_eq!(ran.code, 0, "{who}: {}{}", ran.out, ran.err);
    }
    let ran = s.user_subject("wait", &["--slug", "s1", "--session", "Ann", "--clear"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
}

#[test]
fn a_wait_without_a_session_is_the_caller_s_own() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let on = ["--slug", "s1", "--on", "merged:o/r#1"];
    let refused = s.as_subject("Bob", "wait", &on);
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert_eq!(refused.error(), "s1 is assigned to Ann, not Bob");
    let ran = s.as_subject("Ann", "wait", &on);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["waits"][0]["kind"], "merged");
    let cleared = s.as_subject("Ann", "wait", &["--slug", "s1", "--clear"]);
    assert_eq!(
        cleared.json()["cleared"],
        1,
        "{}{}",
        cleared.out,
        cleared.err
    );
}

/// A message Ann sent `to_label`, as omp records `write agent://<pid>` with the mesh's receipt.
fn sent_line(at: &str, to_label: &str, outcome: &str) -> String {
    serde_json::json!({
        "type": "message",
        "timestamp": at,
        "message": {
            "role": "toolResult",
            "toolCallId": "w",
            "toolName": "write",
            "content": [{ "type": "text", "text": "Delivered to 4242." }],
            "details": { "message": {
                "op": "send", "from": "Main", "to": "4242", "toLabel": to_label,
                "receipts": [{ "to": "4242", "outcome": outcome }],
            } },
            "isError": false,
        },
    })
    .to_string()
}

fn received_line(at: &str, from_label: &str) -> String {
    serde_json::json!({
        "type": "custom_message",
        "customType": "irc:incoming",
        "details": { "id": "x", "from": "4242", "fromLabel": from_label, "message": "go ahead" },
        "timestamp": at,
    })
    .to_string()
}

/// `from_label`'s acknowledgement on omp's `?progress` channel: the real answer is still to come.
fn progress_line(at: &str, from_label: &str) -> String {
    serde_json::json!({
        "type": "custom_message",
        "customType": "irc:incoming",
        "details": {
            "id": "x", "from": "4242", "fromLabel": from_label, "message": "Known; fixing it now.",
            "progress": true,
        },
        "timestamp": at,
    })
    .to_string()
}

#[test]
fn a_session_waits_on_the_main_session_only_with_a_question_it_has_not_answered() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let on = ["--slug", "s1", "--on", "main"];
    let refused = s.as_subject("Ann", "wait", &on);
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert!(
        refused
            .error()
            .starts_with("`main`: you sent Q nothing since its last answer, so it owes you none."),
        "{}",
        refused.error()
    );
    assert!(refused.error().contains("end your turn with no wait"));

    let file = s.world.state_dir().join("ann.jsonl");
    {
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        crate::store::sessions::set_session_file(&db, KEY, "Ann", file.to_str()).unwrap();
    }
    let write =
        |lines: &[String]| std::fs::write(&file, format!("{}\n", lines.join("\n"))).unwrap();
    // A message to another session, or one the mesh did not deliver to the main session, asks it nothing.
    write(&[
        sent_line("2026-12-13T10:00:00Z", "Bob", "woken"),
        sent_line("2026-12-13T10:01:00Z", "Q", "refused"),
    ]);
    assert_eq!(s.as_subject("Ann", "wait", &on).code, 1);

    let asked = sent_line("2026-12-13T10:02:00Z", "Q", "woken");
    write(std::slice::from_ref(&asked));
    let ran = s.as_subject("Ann", "wait", &on);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let wait = &ran.json()["waits"][0];
    assert_eq!(
        (wait["kind"].as_str(), wait["target"].as_str()),
        (Some("main"), Some("2026-12-13T10:02:00Z")),
        "the wait names the question it waits on"
    );
    let declared = wait["declared"].clone();

    // Re-declared on the same question (a follow-up message is still that question): its age, and the one reminder the
    // supervisor keys on it, are kept.
    write(&[
        asked.clone(),
        sent_line("2026-12-13T10:04:00Z", "Q", "injected"),
    ]);
    let again = s.as_subject("Ann", "wait", &on);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert_eq!(
        (
            again.json()["waits"][0]["target"].as_str(),
            &again.json()["waits"][0]["declared"]
        ),
        (Some("2026-12-13T10:02:00Z"), &declared),
        "same question, same declaration"
    );

    // The main session's progress note is no answer: the question stays open and the wait is accepted.
    write(&[asked.clone(), progress_line("2026-12-13T10:03:00Z", "Q")]);
    let ran = s.as_subject("Ann", "wait", &on);
    assert_eq!(
        ran.code, 0,
        "a progress note is no answer: {}{}",
        ran.out, ran.err
    );

    // Answered: the question is closed, so a new wait on main needs a new question.
    write(&[asked.clone(), received_line("2026-12-13T10:05:00Z", "Q")]);
    assert_eq!(s.as_subject("Ann", "wait", &on).code, 1);
    write(&[
        asked,
        received_line("2026-12-13T10:05:00Z", "Q"),
        sent_line("2026-12-13T10:06:00Z", "Q", "injected"),
    ]);
    assert_eq!(s.as_subject("Ann", "wait", &on).code, 0);
}

#[test]
fn the_main_session_sets_a_sessions_wait_on_itself_without_a_question() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    let ran = s.as_subject(
        "Q",
        "wait",
        &["--slug", "s1", "--session", "Ann", "--on", "main"],
    );
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["waits"][0]["kind"], "main");
}

#[test]
fn show_carries_the_watcher_once_the_ticket_has_one() {
    let s = Suite::new();
    s.user_subject("add", &["--slug", "s1", "--session", "Ann"]);
    assert!(
        s.user_subject("show", &["--slug", "s1"])
            .json()
            .get("watcher")
            .is_none()
    );
    {
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        crate::watcher::store::ensure_open(&db, 1_800_000_000.0).unwrap();
    }
    let shown = s.user_subject("show", &["--slug", "s1"]).json();
    assert!(shown["watcher"].is_object(), "{shown}");
    assert!(shown["watcher"]["state"].is_null(), "{shown}");
}
