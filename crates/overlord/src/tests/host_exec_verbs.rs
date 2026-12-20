//! `overlord node host-exec|host-exec-lock` through a verb server (`verb_support`), across a linked fake vault node
//! (`link_fake_vault_node`: a real node vault on a fake Mac helper): the main session's command reaches the Mac with
//! the workspace's `nodes.host-exec` and its answer comes back; a worker, a session placed on a node and an `off`
//! setting are refused before anything reaches the node; every call leaves an audit row with the argv and never the
//! output.

use std::sync::{Arc, Mutex};

use overlord_db::testdb;
use overlord_node_proto::host_exec::{HostExecAnswer, HostExecMode, HostExecRefusal};
use overlord_testkit::World;
use serde_json::{Value, json};

use crate::node::node_vault::fake::FakeVaultWorld;
use crate::node::node_vault::platform::HelperCapabilities;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::remote::Routed;
use crate::rpc::remote::fake_node::{FakeCaps, FakeNode, link_fake_vault_node};
use crate::store::sessions::add_node_session;
use crate::tests::verb_support;

const KEY: &str = "/test/workspace";
const MAC: &str = "loup-laptop-vault";

/// Fields drop in order: the host before the world's dir that holds its socket.
struct Suite {
    _host: verb_support::Hosted,
    world: World,
    mac: FakeVaultWorld,
    _node: FakeNode,
}

impl Suite {
    /// A workspace with `Lead` its main session, `Ann` a worker and `Remote` a session placed on the Mac's node, and a
    /// vault node whose Mac helper's floor is `floor`.
    async fn new(floor: HostExecMode) -> Suite {
        let world = World::new();
        let mac = FakeVaultWorld::new();
        mac.platform.set_capabilities(Some(HelperCapabilities {
            biometric: true,
            host_exec: floor,
            ..HelperCapabilities::default()
        }));
        let node = link_fake_vault_node(
            crate::node::link::Links::on_testdb(Arc::new(overlord_core::FixedClock::new(1_000.0))),
            Arc::new(Mutex::new(testdb())),
            MAC,
            FakeCaps::FULL,
            &mac,
        )
        .await;
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(Routed::new(
                Arc::new(FakeHost::of(Arc::new(Mutex::new(FakeRpc::new())))),
                Arc::clone(&node.links),
            )),
        );
        let s = Suite {
            _host: host,
            world,
            mac,
            _node: node,
        };
        assert_eq!(
            s.run("", &["init", "--project", KEY, "--main", "Lead"]).0,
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
        assert_eq!(s.run("", &ann).0, 0);
        let db = s.db();
        add_node_session(&db, KEY, "Remote", MAC, None, 1.0).unwrap();
        s
    }

    fn db(&self) -> overlord_db::Db {
        overlord_db::Db::open(
            &overlord_db::path_in(&self.world.state_dir()),
            &self.world.env,
        )
        .unwrap()
    }

    /// `overlord <args>` as `session`, or from the user's shell when `session` is empty: its exit code and output.
    fn run(&self, session: &str, args: &[&str]) -> (i32, String) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args).env("OVERLORD_SESSION", session);
        if !session.is_empty() {
            cli.env("OVERLORD_KEY", KEY);
        }
        let out = cli.run();
        (out.code, format!("{}{}", out.stdout, out.stderr))
    }

    fn json(&self, session: &str, args: &[&str]) -> Value {
        let (code, out) = self.run(session, args);
        assert_eq!(code, 0, "{out}");
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
    }

    /// The user sets `nodes.host-exec` from their shell, approved in the panel.
    fn set_mode(&self, mode: &str) {
        let out = verb_support::Cli::new(&self.world)
            .args([
                "config",
                "set",
                "--project",
                KEY,
                "--id",
                "nodes.host-exec",
                "--value",
                mode,
            ])
            .env("OVERLORD_SESSION", "")
            .approved()
            .run();
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    }

    /// Every `web_audit` row of `verb`: subject, target, outcome, detail.
    fn audit(&self, verb: &str) -> Vec<(String, String, String, Value)> {
        self.db()
            .conn()
            .prepare(
                "SELECT subject, target, outcome, coalesce(detail, 'null') FROM web_audit WHERE verb = ? ORDER BY id",
            )
            .unwrap()
            .query_map([verb], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .into_iter()
            .map(|(s, t, o, d)| (s, t, o, serde_json::from_str(&d).unwrap()))
            .collect()
    }

    /// The Mac helper's `host-exec` calls so far.
    fn mac_runs(&self) -> Vec<String> {
        self.mac
            .platform
            .calls()
            .into_iter()
            .filter(|c| c.starts_with("host-exec"))
            .collect()
    }
}

fn sw_vers_ran() -> HostExecAnswer {
    HostExecAnswer::Ran {
        mode: HostExecMode::Ask,
        window_until_ts: None,
        exit_code: 0,
        timed_out: false,
        stdout: "ProductName: macOS\nsecret-output\n".to_owned(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: 9,
    }
}

// Two worker threads: the verb blocks its thread on the in-process verb server, and the fake node answers on the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_main_session_runs_a_command_on_the_mac_under_ask_and_the_audit_keeps_its_argv_not_its_output()
 {
    let s = Suite::new(HostExecMode::Ask).await;
    s.mac.platform.then_host_exec(sw_vers_ran());
    let ran = s.json(
        "Lead",
        &[
            "node",
            "host-exec",
            MAC,
            "--argv",
            "sw_vers",
            "--argv",
            "; rm -rf ~",
        ],
    );
    assert_eq!(ran["node"], json!(MAC));
    assert_eq!(ran["mode"], json!("ask"));
    assert_eq!(ran["exit_code"], json!(0));
    assert_eq!(ran["stdout"], json!("ProductName: macOS\nsecret-output\n"));
    assert_eq!(ran["refused"], json!(null));
    assert_eq!(
        s.mac_runs(),
        ["host-exec --mode ask --who session:Lead --timeout 60 -- sw_vers ; rm -rf ~"],
        "the default mode and timeout, the argv as given"
    );

    let rows = s.audit("node.host_exec");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (subject, target, outcome, detail) = &rows[0];
    assert_eq!(
        (subject.as_str(), target.as_str(), outcome.as_str()),
        ("session:Lead", MAC, "ok")
    );
    assert_eq!(detail["argv"], json!(["sw_vers", "; rm -rf ~"]));
    assert_eq!(detail["mode"], json!("ask"));
    assert_eq!(detail["applied"], json!("ask"));
    assert_eq!(detail["exit_code"], json!(0));
    assert!(
        !detail.to_string().contains("secret-output"),
        "the audit never holds the output: {detail}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_or_a_session_on_a_node_is_refused_and_nothing_reaches_the_mac() {
    let s = Suite::new(HostExecMode::NeverAsk).await;
    s.set_mode("never-ask");
    for session in ["Ann", "Remote"] {
        for args in [
            &["node", "host-exec", MAC, "--argv", "id"][..],
            &["node", "host-exec-lock", MAC][..],
        ] {
            let (code, out) = s.run(session, args);
            assert_ne!(code, 0, "{session} {args:?}: {out}");
            assert!(
                out.contains("only Lead"),
                "{session} {args:?} is refused as not the main session: {out}"
            );
        }
    }
    assert_eq!(s.mac_runs(), Vec::<String>::new());
    assert_eq!(s.audit("node.host_exec"), Vec::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grant_30m_reaches_the_mac_and_the_lock_closes_its_window() {
    let s = Suite::new(HostExecMode::NeverAsk).await;
    s.set_mode("grant-30m");
    s.mac.platform.then_host_exec(HostExecAnswer::Ran {
        mode: HostExecMode::Grant30m,
        window_until_ts: Some(2_800.0),
        exit_code: 0,
        timed_out: false,
        stdout: String::new(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: 3,
    });
    let ran = s.json("Lead", &["node", "host-exec", MAC, "--argv", "sw_vers"]);
    assert_eq!(ran["mode"], json!("grant-30m"));
    assert_eq!(ran["window_until_ts"].as_f64(), Some(2_800.0));
    let locked = s.json("Lead", &["node", "host-exec-lock", MAC]);
    assert_eq!(locked, json!({ "node": MAC, "locked": true }));
    assert_eq!(
        s.mac_runs(),
        [
            "host-exec --mode grant-30m --who session:Lead --timeout 60 -- sw_vers",
            "host-exec-lock"
        ]
    );
    let rows = s.audit("node.host_exec_lock");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].2, "ok");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn off_refuses_before_the_mac_and_a_denial_comes_back_as_refused() {
    let s = Suite::new(HostExecMode::NeverAsk).await;
    s.set_mode("off");
    let (code, out) = s.run("Lead", &["node", "host-exec", MAC, "--argv", "id"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("`nodes.host-exec` is `off`"), "{out}");
    assert_eq!(s.mac_runs(), Vec::<String>::new());

    s.set_mode("ask");
    s.mac.platform.then_host_exec(HostExecAnswer::Refused {
        code: HostExecRefusal::Denied,
        mode: Some(HostExecMode::Ask),
        detail: "the user denied it on the Mac".to_owned(),
    });
    let refused = s.json("Lead", &["node", "host-exec", MAC, "--argv", "id"]);
    assert_eq!(refused["refused"], json!("denied"));
    assert_eq!(refused["detail"], json!("the user denied it on the Mac"));

    let (code, out) = s.run(
        "Lead",
        &[
            "node",
            "host-exec",
            MAC,
            "--argv",
            "id",
            "--timeout-s",
            "601",
        ],
    );
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("1 to 600"), "{out}");

    let outcomes: Vec<(String, Value)> = s
        .audit("node.host_exec")
        .into_iter()
        .map(|(_, _, outcome, detail)| (outcome, detail))
        .collect();
    assert_eq!(outcomes.len(), 3, "{outcomes:?}");
    assert_eq!(outcomes[0].0, "refused");
    assert_eq!(outcomes[0].1["mode"], json!("off"));
    assert_eq!(outcomes[1].0, "refused");
    assert_eq!(outcomes[1].1["refused"], json!("denied"));
    assert_eq!(outcomes[2].0, "refused");
}
