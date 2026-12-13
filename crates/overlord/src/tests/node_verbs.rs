//! `overlord node enroll|list|revoke` through a verb server (`verb_support`): the main session and the user run them,
//! any other session is refused.

use std::sync::{Arc, Mutex};

use overlord_testkit::World;
use serde_json::{Value, json};

use crate::rpc::fake::{FakeHost, FakeRpc};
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
fn the_main_session_enrolls_lists_and_revokes_a_node() {
    let s = Suite::new();
    let (code, issued) = s.as_session("Lead", &["node", "enroll", LAPTOP]);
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
    s.as_session("Lead", &["node", "enroll", LAPTOP]);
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
