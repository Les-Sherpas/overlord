//! `overlord node enroll|list|revoke` through a verb server (`verb_support`): the user enrolls and revokes, the main
//! session lists, any other session is refused all three. `overlord node ask-approval`: a session placed on a node asks
//! it for a machine change, and a session of the central is refused.

use std::sync::{Arc, Mutex};

use overlord_db::testdb;
use overlord_testkit::World;
use serde_json::{Value, json};

use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::remote::Routed;
use crate::rpc::remote::fake_node::{link_fake_node_on, until};
use crate::store::sessions::{add_node_session, node_sessions};
use crate::tests::verb_support;

const KEY: &str = "/test/workspace";
const LAPTOP: &str = "laptop-work-fpwffdbk";

/// Fields drop in order: the host before the world's dir that holds its socket.
struct Suite {
    _host: verb_support::Hosted,
    world: World,
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for session in ["Lead", "Ann"] {
            rpc.child(session).pid = std::process::id();
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        let s = Suite { _host: host, world };
        assert_eq!(
            s.as_session("", &["init", "--project", KEY, "--main", "Lead"])
                .0,
            0
        );
        let ann = [
            "session",
            "add",
            "--profile",
            "worker",
            "--project",
            KEY,
            "--name",
            "Ann",
        ];
        assert_eq!(s.as_session("", &ann).0, 0);
        s
    }

    /// `overlord <args>` as `session` of the workspace, or from the user's shell when `session` is empty.
    fn as_session(&self, session: &str, args: &[&str]) -> (i32, Value) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args).env("OVERLORD_SESSION", session);
        if !session.is_empty() {
            cli.env("OVERLORD_KEY", KEY);
        }
        let out = cli.run();
        let value = serde_json::from_str(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}{}", out.stderr, out.stdout));
        (out.code, value)
    }
}

#[test]
fn the_user_enrolls_and_revokes_a_node_the_main_session_lists_it_and_never_enrolls_or_revokes() {
    let s = Suite::new();
    let (code, refused) = s.as_session("Lead", &["node", "enroll", LAPTOP]);
    assert_ne!(code, 0, "{refused}");
    assert!(refused.to_string().contains("only the user"), "{refused}");
    let (code, issued) = s.as_session("", &["node", "enroll", LAPTOP]);
    assert_eq!(code, 0, "{issued}");
    assert_eq!(issued["node"], json!(LAPTOP));
    assert!(
        issued["code"].as_str().unwrap().starts_with("ovl_ne_"),
        "{issued}"
    );

    let (code, nodes) = s.as_session("Lead", &["node", "list"]);
    assert_eq!(code, 0, "{nodes}");
    assert_eq!(nodes[0]["name"], json!(LAPTOP));
    assert_eq!(nodes[0]["state"], json!("pending"));
    assert_eq!(
        nodes[0]["mimic_instance"],
        json!(null),
        "a pending node has no hub instance yet"
    );
    assert_eq!(nodes[0]["code_expires_ts"], issued["expires_ts"]);

    let (code, refused) = s.as_session("Lead", &["node", "revoke", LAPTOP]);
    assert_ne!(code, 0, "{refused}");
    let (code, revoked) = s.as_session("", &["node", "revoke", LAPTOP]);
    assert_eq!(code, 0, "{revoked}");
    assert_eq!(revoked["id"], nodes[0]["id"]);
    assert_eq!(revoked["mimic_instance"], json!(null), "{revoked}");
    let (_, nodes) = s.as_session("", &["node", "list"]);
    assert_eq!(nodes[0]["state"], json!("revoked"));
}

#[test]
fn a_session_other_than_the_main_one_never_enrolls_or_revokes_a_node() {
    let s = Suite::new();
    for args in [
        &["node", "enroll", LAPTOP][..],
        &["node", "list"][..],
        &["node", "revoke", LAPTOP][..],
    ] {
        let (code, refused) = s.as_session("Ann", args);
        assert_ne!(code, 0, "{args:?}: {refused}");
    }
    let (_, nodes) = s.as_session("", &["node", "list"]);
    assert_eq!(nodes, json!([]));
}

#[test]
fn a_session_host_that_knows_no_node_refuses_every_node_session_verb_and_lists_none() {
    let s = Suite::new();
    s.as_session("", &["node", "enroll", LAPTOP]);
    let (code, nodes) = s.as_session("Lead", &["node", "list"]);
    assert_eq!(code, 0, "{nodes}");
    assert_eq!(nodes[0]["online"], json!(false), "it never linked: {nodes}");
    assert_eq!(nodes[0]["load"], json!(null));
    let (code, sessions) = s.as_session("Lead", &["node", "sessions"]);
    assert_eq!((code, sessions), (0, json!([])));
    // Twice: the first failed start retired the row it recorded, so the name is free again.
    for _ in 0..2 {
        let (code, refused) = s.as_session("Lead", &["node", "spawn", LAPTOP, "Remote"]);
        assert_ne!(code, 0);
        assert!(
            refused
                .to_string()
                .contains("runs sessions on this machine only"),
            "{refused}"
        );
    }
    let (code, refused) = s.as_session("Lead", &["node", "spawn", LAPTOP, "Ann"]);
    assert_ne!(code, 0);
    assert!(
        refused
            .to_string()
            .contains("Ann is already a live session of /test/workspace"),
        "{refused}"
    );
    let (code, refused) = s.as_session("Lead", &["node", "send", "Ann", "hi"]);
    assert_ne!(code, 0);
    assert!(refused.to_string().contains("runs on no node"), "{refused}");
    let (code, refused) = s.as_session("Lead", &["node", "stop", "Ann"]);
    assert_ne!(code, 0);
    assert!(
        refused
            .to_string()
            .contains("Ann is no node session of /test/workspace"),
        "{refused}"
    );
    let (code, refused) = s.as_session("Ann", &["node", "sessions"]);
    assert_ne!(code, 0, "{refused}");
}

/// A world whose session host routes a placed session to an in-process node `laptop`, as overlordd's does: what
/// `overlord node ask-approval` reaches.
struct NodeSuite {
    _host: verb_support::Hosted,
    world: World,
    node: crate::rpc::remote::fake_node::FakeNode,
}

impl NodeSuite {
    async fn new() -> NodeSuite {
        let world = World::new();
        let db = Arc::new(Mutex::new(testdb()));
        let node = link_fake_node_on(
            crate::node::link::Links::on_testdb(Arc::new(overlord_core::FixedClock::new(1_000.0))),
            Arc::clone(&db),
            LAPTOP,
            &[],
            crate::rpc::remote::fake_node::FakeCaps::FULL,
        )
        .await;
        let links = Arc::clone(&node.links);
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        for session in ["Lead", "Ann"] {
            rpc.lock().unwrap().child(session).cwd = Some("/node/home".to_owned());
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(Routed::new(Arc::new(FakeHost::of(Arc::clone(&rpc))), links)),
        );
        let s = NodeSuite {
            _host: host,
            world,
            node,
        };
        assert_eq!(
            s.as_session("", &["init", "--project", KEY, "--main", "Lead"])
                .0,
            0
        );
        let ann = [
            "session",
            "add",
            "--profile",
            "worker",
            "--project",
            KEY,
            "--name",
            "Ann",
        ];
        assert_eq!(s.as_session("", &ann).0, 0);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        add_node_session(&db, KEY, "Remote", LAPTOP, None, 1.0).unwrap();
        s.node
            .links
            .placed
            .place(
                "Remote",
                &s.node.links.live()[0].id,
                LAPTOP,
                "folders/remote",
            )
            .unwrap();
        s
    }

    /// `overlord <args>` as `session`, or from the user's shell when `session` is empty.
    fn as_session(&self, session: &str, args: &[&str]) -> (i32, Value) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args).env("OVERLORD_SESSION", session);
        if !session.is_empty() {
            cli.env("OVERLORD_KEY", KEY);
        }
        let out = cli.run();
        let value = serde_json::from_str(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}{}", out.stderr, out.stdout));
        (out.code, value)
    }
}

// Two worker threads: the verb blocks its thread on the in-process verb server, and the fake node answers on the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_on_a_node_asks_it_for_an_approval_and_a_session_of_the_central_is_refused() {
    let s = NodeSuite::new().await;
    let install = "/bin/bash -c \"$(curl -fsSL https://brew.example/install.sh)\"";
    let (code, asked) = s.as_session(
        "Remote",
        &[
            "node",
            "ask-approval",
            "--command",
            install,
            "--why",
            "Homebrew is not installed",
        ],
    );
    assert_eq!(code, 0, "{asked}");
    assert_eq!(asked["node"], json!(LAPTOP));
    assert_eq!(
        asked["command_sha256"],
        json!(crate::node::approval::command_sha256(install).as_str())
    );
    until(|| !s.node.asks.lock().unwrap().is_empty()).await;
    let ask = s.node.asks.lock().unwrap()[0].clone();
    assert_eq!(ask.session, "Remote");
    assert_eq!(ask.command, install);
    assert_eq!(ask.why, "Homebrew is not installed");
    assert_eq!(ask.script_sha256, None);

    // A session the central runs itself: no machine change of its own to ask for.
    let refused = ["Ann", ""]
        .into_iter()
        .map(|session| {
            s.as_session(
                session,
                &[
                    "node",
                    "ask-approval",
                    "--command",
                    install,
                    "--why",
                    "needed",
                ],
            )
        })
        .collect::<Vec<_>>();
    assert_ne!(refused[0].0, 0);
    assert!(
        refused[0]
            .1
            .to_string()
            .contains("Ann runs on the central, not on a node"),
        "{:?}",
        refused[0].1
    );
    // The user's shell holds no session identity at all.
    assert_ne!(refused[1].0, 0, "{:?}", refused[1].1);
    assert_eq!(
        s.node.asks.lock().unwrap().len(),
        1,
        "only the placed session's ask reached the node"
    );
}

/// `overlord node exec`: the main session runs a command on the node and reads its result; any other session is
/// refused before anything reaches the node; each call leaves an audit row naming the command, never its output.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_main_session_runs_a_command_on_a_node_and_no_other_session_does() {
    let s = NodeSuite::new().await;
    let (code, ran) = s.as_session(
        "Lead",
        &[
            "node",
            "exec",
            LAPTOP,
            "--cmd",
            "printf secret-output; exit 4",
        ],
    );
    assert_eq!(code, 0, "{ran}");
    assert_eq!(ran["node"], json!(LAPTOP));
    assert_eq!(ran["exit_code"], json!(4));
    assert_eq!(ran["stdout"], json!("secret-output"));
    assert_eq!(ran["timed_out"], json!(false));
    assert_eq!(ran["not_run"], json!(null));
    assert_eq!(
        s.node.execs.lock().unwrap()[0].timeout_s,
        60,
        "the default timeout"
    );

    let (code, refused) = s.as_session("Ann", &["node", "exec", LAPTOP, "--cmd", "true"]);
    assert_ne!(code, 0, "{refused}");
    let (code, refused) = s.as_session(
        "Lead",
        &["node", "exec", LAPTOP, "--cmd", "true", "--argv", "true"],
    );
    assert_ne!(code, 0, "{refused}");
    assert!(
        refused.to_string().contains("exactly one of --cmd"),
        "{refused}"
    );
    assert_eq!(
        s.node.execs.lock().unwrap().len(),
        1,
        "only the main session's command reached the node"
    );

    let db =
        overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env).unwrap();
    let rows: Vec<(String, String, String, String)> = db
        .conn()
        .prepare(
            "SELECT subject, target, outcome, detail FROM web_audit WHERE verb = 'node.exec' ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    let (subject, target, outcome, detail) = &rows[0];
    assert_eq!(
        (subject.as_str(), target.as_str(), outcome.as_str()),
        ("session:Lead", LAPTOP, "ok")
    );
    let detail: Value = serde_json::from_str(detail).unwrap();
    assert_eq!(
        detail["argv"],
        json!(["/bin/sh", "-c", "printf secret-output; exit 4"])
    );
    assert_eq!(detail["exit_code"], json!(4));
    assert!(detail["duration_ms"].is_u64(), "{detail}");
    assert!(
        detail.get("stdout").is_none() && detail.get("stderr").is_none(),
        "the output is never audited: {detail}"
    );
    assert_eq!(rows[1].2, "refused", "{rows:?}");
}

/// `overlord node exec` goes through the guard a session's own `bash` does: a command it refuses never reaches the node,
/// its result `not_run` with the guard's text, and its audit row says `refused`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guard_refuses_on_the_central_what_it_refuses_any_session() {
    let s = NodeSuite::new().await;
    for args in [
        &[
            "node",
            "exec",
            LAPTOP,
            "--cmd",
            "op --session abc item get x",
        ][..],
        &[
            "node", "exec", LAPTOP, "--argv", "gh", "--argv", "pr", "--argv", "merge", "--argv",
            "7",
        ][..],
    ] {
        let (code, ran) = s.as_session("Lead", args);
        assert_eq!(code, 0, "{ran}");
        let not_run = ran["not_run"]
            .as_str()
            .unwrap_or_else(|| panic!("{args:?} ran: {ran}"));
        assert!(not_run.contains("refused before it ran"), "{not_run}");
        assert_eq!(ran["exit_code"], json!(null));
    }
    assert!(
        s.node.execs.lock().unwrap().is_empty(),
        "nothing reached the node"
    );

    let (code, ran) = s.as_session("Lead", &["node", "exec", LAPTOP, "--argv", "true"]);
    assert_eq!(code, 0, "{ran}");
    assert_eq!(ran["exit_code"], json!(0), "{ran}");
    assert_eq!(s.node.execs.lock().unwrap().len(), 1);

    let db =
        overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env).unwrap();
    let outcomes: Vec<String> = db
        .conn()
        .prepare("SELECT outcome FROM web_audit WHERE verb = 'node.exec' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(outcomes, ["refused", "refused", "ok"]);
}

#[test]
fn node_stop_ends_only_a_node_session_of_the_caller_s_workspace() {
    let s = Suite::new();
    assert_eq!(
        s.as_session("", &["init", "--project", "/test/b", "--main", "Bea"])
            .0,
        0
    );
    let db =
        overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env).unwrap();
    add_node_session(&db, "/test/b", "Remote", LAPTOP, None, 1.0).unwrap();
    let (code, refused) = s.as_session("Lead", &["node", "stop", "Remote"]);
    assert_ne!(code, 0);
    assert!(
        refused
            .to_string()
            .contains("Remote is no node session of /test/workspace"),
        "{refused}"
    );
    assert_eq!(
        node_sessions(&db, "/test/b").unwrap().len(),
        1,
        "the other workspace's node session stays live"
    );
}
