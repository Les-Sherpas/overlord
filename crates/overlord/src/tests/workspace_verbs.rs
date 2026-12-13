//! The TS CLI suite's cases for layer 06's verbs, through the built `overlord` as a verb server's client
//! (`verb_support`): each command runs as `Q`, the main session, by default (her session token), or from the user's shell; a session
//! no workspace holds has no token. Cases that need later layers' verbs seed their rows with SQL (subjects, pins).

use crate::tests::verb_support;

use std::sync::{Arc, Mutex};

use crate::rpc::fake::{FakeHost, FakeRpc};
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/workspace";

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
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{e}: {}", self.out))
    }

    fn both(&self) -> String {
        format!("{}{}", self.err, self.out)
    }
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for session in ["Q", "Ann", "Bob"] {
            rpc.child(session).pid = std::process::id();
        }
        rpc.child("Mallory").pid = 999_999;
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        Suite { _host: host, world }
    }

    /// `overlord <args>` as the main session `Q`, with `extra` over that.
    fn run_with(&self, extra: &[(&str, &str)], args: &[&str]) -> Ran {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args).env("OVERLORD_SESSION", "Q");
        for (k, v) in extra {
            cli.env(k, v);
        }
        let out = cli.run();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }

    fn run(&self, args: &[&str]) -> Ran {
        self.run_with(&[], args)
    }

    /// `overlord <args>` from the user's shell.
    fn user(&self, args: &[&str]) -> Ran {
        self.run_with(&[("OVERLORD_SESSION", "")], args)
    }

    fn sql(&self, sql: &str, params: impl rusqlite::Params) {
        let conn =
            rusqlite::Connection::open(overlord_db::path_in(&self.world.state_dir())).unwrap();
        conn.execute(sql, params).unwrap();
    }
}

/// A session's name is its address on the one IRC mesh every workspace shares: `session add` reserves it, and refuses
/// one another workspace's session carries, in any letter case.
#[test]
fn session_add_reserves_the_name_and_refuses_another_workspaces_session() {
    let s = Suite::new();
    for (key, main) in [(KEY, "Lead"), ("/test/other", "Zed")] {
        assert_eq!(s.user(&["init", "--project", key, "--main", main]).code, 0);
    }
    let add = |key: &str, name: &str| s.user(&["session", "add", "--project", key, "--name", name]);
    assert_eq!(add(KEY, "Ann").code, 0);
    let taken = add("/test/other", "ann");
    assert_eq!(
        (taken.code, taken.json()),
        (1, json!({ "error": format!("ann is a session of {KEY}") }))
    );
    // The same workspace's own row is updated, not refused.
    assert_eq!(add(KEY, "Ann").code, 0);
    // A case variant in the same workspace is another session under one address: refused.
    let variant = add(KEY, "ann");
    assert_eq!(
        (variant.code, variant.json()),
        (1, json!({ "error": format!("ann is a session of {KEY}") }))
    );
    let conn = rusqlite::Connection::open(overlord_db::path_in(&s.world.state_dir())).unwrap();
    let reserved: i64 = conn
        .query_row(
            "SELECT count(*) FROM session_names WHERE name = 'Ann'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reserved, 1);
}

#[test]
fn round_trip_init_session_and_workspaces() {
    let s = Suite::new();
    assert_eq!(
        s.user(&["init", "--project", KEY, "--main", "Lead", "--pane", "p0"])
            .code,
        0
    );
    let ann = s.user(&[
        "session",
        "add",
        "--profile",
        "worker",
        "--project",
        KEY,
        "--name",
        "Ann",
        "--pane",
        "p1",
    ]);
    assert_eq!((ann.code, ann.json()["pane"].clone()), (0, json!("p1")));
    // The row main sessions with its profile and whether it is the main session.
    let printed = ann.json();
    assert_eq!(
        printed.as_object().unwrap().keys().collect::<Vec<_>>(),
        [
            "name",
            "profile",
            "main",
            "pane",
            "home",
            "tab",
            "brief",
            "model",
            "joined",
            "last_activity",
            "retired",
            "open_subjects",
            "idle",
            "idle_since",
            "scale_in",
            "fallback"
        ]
    );
    assert!(s.user(&["workspaces"]).out.contains(KEY));
    let retired = s.user(&["session", "retire", "--project", KEY, "--name", "Ann"]);
    assert!(retired.json()["retired"].is_string(), "{}", retired.out);
    assert_eq!(retired.code, 0);
    // No --project and no start identity: refused before the verb runs.
    let bare = s.run_with(
        &[("OVERLORD_SESSION", "")],
        &["session", "add", "--profile", "worker", "--name", "Ann"],
    );
    assert_eq!(
        (bare.code, bare.json()),
        (
            1,
            json!({ "error": "no workspace key: pass --project <key or name>, or run from a workspace's session" })
        )
    );
    let unknown = s.user(&[
        "session",
        "add",
        "--profile",
        "worker",
        "--project",
        "/g/none",
        "--name",
        "Ann",
    ]);
    assert_eq!(
        (unknown.code, unknown.json()),
        (
            1,
            json!({ "error": "no workspace '/g/none' in the db: run `overlord init` first" })
        )
    );
    let nobody = s.user(&["session", "retire", "--project", KEY, "--name", "Nobody"]);
    assert_eq!(
        (nobody.code, nobody.json()),
        (
            1,
            json!({ "error": "no session 'Nobody' in workspace '/test/workspace'" })
        )
    );
}

#[test]
fn overlord_id_says_what_an_id_names_new_or_old() {
    let s = Suite::new();
    let key = "/test/ids";
    assert_eq!(s.user(&["init", "--project", key, "--main", "Q"]).code, 0);
    s.sql("INSERT INTO id_seq (workspace, last) VALUES (?, 2)", [key]);
    s.sql(
        "INSERT INTO subjects (workspace, slug, title, created_ts, id, old_id) VALUES (?, 'm1', '', 1, 'B', '3a0f')",
        [key],
    );
    s.sql(
        "INSERT INTO pins (workspace, id, title, text, level, created_ts, updated_ts, old_id) VALUES (?, 'C', 'T', '', 'LOW', 1, 1, '3a0f')",
        [key],
    );
    assert_eq!(
        s.run(&["id", "--project", key, "--id", "B"]).json(),
        json!([{ "kind": "subject", "id": "B", "key": "m1", "old_id": "3a0f", "title": "" }])
    );
    // An old id two kinds shared: both hits, each noted.
    let old = s.run(&["id", "--project", key, "--id", "3a0f"]);
    let kinds: Vec<(String, String)> = old
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["kind"].as_str().unwrap().to_owned(),
                h["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("subject".to_owned(), "B".to_owned()),
            ("pin".to_owned(), "C".to_owned())
        ]
    );
    assert!(
        old.err.contains("3a0f is the old id of pin C"),
        "{}",
        old.err
    );
    // In no table and no proposal: refused, naming the workspace.
    let missing = s.run(&["id", "--project", key, "--id", "zz"]);
    assert_eq!(missing.code, 1);
    assert!(
        missing.json()["error"]
            .as_str()
            .unwrap()
            .contains("no id 'zz' in workspace '/test/ids'")
    );
}

#[test]
fn pin_only_the_main_writes_the_panels_flag_marks_done_and_list_keeps_open_ones() {
    let s = Suite::new();
    let key = "/test/pins";
    assert_eq!(s.user(&["init", "--project", key, "--main", "Q"]).code, 0);
    s.run(&[
        "session",
        "add",
        "--profile",
        "worker",
        "--project",
        key,
        "--name",
        "Ann",
    ]);
    let added = s.run(&[
        "pin",
        "add",
        "--project",
        key,
        "--title",
        "Jitsi room for Thursday",
        "--text",
        "Bring the badge",
        "--link",
        "https://meet.jit.si/thursday",
        "--link",
        "https://docs.example/agenda",
        "--cmd",
        "just jitsi-rotate",
        "--level",
        "HIGH",
    ]);
    assert_eq!(added.code, 0, "{}", added.both());
    let pin = added.json();
    assert_eq!(
        (&pin["title"], &pin["text"]),
        (&json!("Jitsi room for Thursday"), &json!("Bring the badge"))
    );
    let untitled = s.run(&["pin", "add", "--project", key, "--text", "a body"]);
    assert_ne!(untitled.code, 0, "{}", untitled.both());
    assert!(untitled.both().contains("--title"), "{}", untitled.both());
    assert_eq!(
        (
            &pin["cmd"],
            &pin["done"],
            &pin["id"],
            &pin["level"],
            &pin["links"]
        ),
        (
            &json!("just jitsi-rotate"),
            &Value::Null,
            &json!("B"),
            &json!("HIGH"),
            &json!([
                "https://meet.jit.si/thursday",
                "https://docs.example/agenda"
            ])
        )
    );
    for argv in [
        &["pin", "add", "--project", key, "--title", "from an agent"][..],
        &[
            "pin",
            "edit",
            "--project",
            key,
            "--id",
            "B",
            "--title",
            "hijacked",
        ],
        &["pin", "done", "--project", key, "--id", "B"],
    ] {
        let by_session = s.run_with(&[("OVERLORD_SESSION", "Ann")], argv);
        assert_ne!(by_session.code, 0);
        assert!(
            by_session
                .both()
                .contains("only Q, this workspace's main session, runs `overlord pin"),
            "{}",
            by_session.both()
        );
    }
    assert_ne!(
        s.run(&[
            "pin",
            "add",
            "--project",
            key,
            "--title",
            "x",
            "--link",
            "meet.jit.si"
        ])
        .code,
        0
    );
    // A pin from before sequential ids, cited as the `pin-<n>` it was shown as, still resolves.
    s.sql(
        "UPDATE pins SET old_id='pin-1' WHERE workspace=? AND id='B'",
        [key],
    );
    let edited = s.run(&[
        "pin",
        "edit",
        "--project",
        key,
        "--id",
        "pin-1",
        "--cmd",
        "",
    ]);
    let view = edited.json();
    assert_eq!(
        (&view["cmd"], &view["id"], &view["title"]),
        (&Value::Null, &json!("B"), &json!("Jitsi room for Thursday"))
    );
    assert!(
        edited.err.contains("pin-1 is the old id of pin B"),
        "{}",
        edited.err
    );
    let from_panel = s.run_with(
        &[("OVERLORD_SESSION", "")],
        &["pin", "done", "--project", key, "--id", "B", "--panel"],
    );
    assert_eq!(from_panel.code, 0, "{}", from_panel.both());
    assert_eq!(s.run(&["pin", "list", "--project", key]).json(), json!([]));
    let all = s.run(&["pin", "list", "--project", key, "--all"]).json();
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_ne!(all[0]["done"], Value::Null);
}

#[test]
fn pin_add_says_how_a_pin_ends_and_edit_drops_its_condition() {
    let s = Suite::new();
    let key = "/test/pins";
    assert_eq!(s.user(&["init", "--project", key, "--main", "Q"]).code, 0);
    let add = |extra: &[&str]| {
        let mut argv = vec!["pin", "add", "--project", key, "--title", "Review"];
        argv.extend_from_slice(extra);
        s.run(&argv)
    };
    let refused = |ran: Ran, words: &str| {
        assert_ne!(ran.code, 0, "{}", ran.both());
        assert!(ran.both().contains(words), "{}", ran.both());
    };
    refused(
        add(&["--until", "ticket:nope"]),
        "no subject 'nope' in workspace '/test/pins'",
    );
    refused(
        add(&["--expires", "5s"]),
        "--expires is a duration like 30m, 18h or 7d, from 1m to 30d",
    );
    let missing = s.world.state_dir().join("missing.md");
    refused(add(&["--doc", missing.to_str().unwrap()]), "no file at");
    let file = s.world.state_dir().join("review.md");
    std::fs::write(&file, "# Review").unwrap();
    let file = file.to_str().unwrap();
    refused(
        add(&["--doc", file, "--cmd", "open it"]),
        "a document pin has no command or links",
    );
    let doc = add(&["--doc", file]);
    assert_eq!(doc.code, 0, "{}", doc.both());
    let canonical = std::fs::canonicalize(file).unwrap();
    assert_eq!(
        (
            &doc.json()["kind"],
            &doc.json()["path"],
            &doc.json()["until"]
        ),
        (
            &json!("doc"),
            &json!(canonical.to_str().unwrap()),
            &Value::Null
        )
    );
    // The same bytes in another copy, under another title: the same document, pinned twice.
    let copy = s.world.state_dir().join("copy.md");
    std::fs::write(&copy, "# Review").unwrap();
    let mut argv = vec!["pin", "add", "--project", key, "--title", "Other title"];
    argv.extend_from_slice(&["--doc", copy.to_str().unwrap()]);
    refused(
        s.run(&argv),
        "(pinned by hand); rename it with the `pin_edit` tool (`id`, `title`)",
    );
    let note = add(&["--until", "pr:Les-Sherpas/overlord#687", "--expires", "18h"]);
    assert_eq!(note.code, 0, "{}", note.both());
    let id = note.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        note.json()["until"],
        json!({ "kind": "pr", "ref": "Les-Sherpas/overlord#687" })
    );
    let edited = s.run(&["pin", "edit", "--project", key, "--id", &id, "--until", ""]);
    assert_eq!(edited.code, 0, "{}", edited.both());
    assert_eq!(edited.json()["until"], Value::Null);
}

#[test]
fn init_refuses_a_session_on_a_recorded_workspace() {
    let s = Suite::new();
    let key = "/test/lifecycle";
    assert_eq!(
        s.user(&["init", "--project", key, "--main", "Q", "--name", "Keep"])
            .code,
        0
    );
    s.run(&[
        "session",
        "add",
        "--profile",
        "worker",
        "--project",
        key,
        "--name",
        "Ann",
    ]);
    let refused = s.run_with(
        &[("OVERLORD_SESSION", "Ann")],
        &["init", "--project", key, "--main", "Ann"],
    );
    assert_ne!(refused.code, 0);
    assert!(
        refused
            .both()
            .contains("only Q, this workspace's main session"),
        "{}",
        refused.both()
    );
    // the user's shell and the main session pass; a session acts in its own workspace only, so never on a new key.
    assert_eq!(
        s.run_with(
            &[("OVERLORD_SESSION", "")],
            &["init", "--project", key, "--main", "Q"]
        )
        .code,
        0
    );
    assert_eq!(
        s.run(&["init", "--project", key, "--main", "Q", "--pane", "p9"])
            .code,
        0
    );
    let elsewhere = s.run_with(
        &[("OVERLORD_SESSION", "Ann")],
        &["init", "--project", "/test/new", "--main", "Ann"],
    );
    assert_eq!(
        (elsewhere.code, elsewhere.json()),
        (
            1,
            json!({ "error": "Ann acts in its own workspace /test/lifecycle, not in /test/new" })
        )
    );
}

#[test]
fn whoami_names_the_proven_session_its_role_and_its_start_key() {
    let s = Suite::new();
    assert_eq!(s.user(&["init", "--project", KEY, "--main", "Q"]).code, 0);
    s.run(&[
        "session",
        "add",
        "--profile",
        "worker",
        "--project",
        KEY,
        "--name",
        "Ann",
    ]);
    let ann = s.run_with(
        &[("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", KEY)],
        &["whoami"],
    );
    assert_eq!(
        ann.json(),
        json!({ "session": "Ann", "key": KEY, "profile": "worker", "main": false })
    );
    // A session its workspace does not hold has no token: overlordd refuses it before any verb.
    for stranger in ["Bob", "Mallory"] {
        let refused = s.run_with(
            &[("OVERLORD_SESSION", stranger)],
            &["whoami", "--project", KEY],
        );
        assert_eq!(
            (refused.code, refused.json()),
            (
                1,
                json!({ "error": "overlordd refused the verb: missing or wrong bearer token, and no session" })
            )
        );
    }
}
