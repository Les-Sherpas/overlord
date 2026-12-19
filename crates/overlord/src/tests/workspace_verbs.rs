//! The TS CLI suite's cases for layer 06's verbs, through the built `overlord` as a verb server's client
//! (`verb_support`): each command runs as `Q`, the main session, by default (her session token), or from the user's shell; a session
//! no workspace holds has no token. Cases that need later layers' verbs seed their rows with SQL (subjects).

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
    assert_eq!(
        s.run(&["id", "--project", key, "--id", "B"]).json(),
        json!([{ "kind": "subject", "id": "B", "key": "m1", "old_id": "3a0f", "title": "" }])
    );
    // An old id resolves to the subject that held it.
    let old = s.run(&["id", "--project", key, "--id", "3a0f"]);
    assert_eq!(
        old.json(),
        json!([{ "kind": "subject", "id": "B", "key": "m1", "old_id": "3a0f", "title": "" }])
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
