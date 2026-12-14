//! `overlord credential grant|search|run` through a verb server (`verb_support`), across a linked fake node holding a
//! vault (`link_fake_vault_node`: a real node vault on the fake `op` and `bw`): a builder opens a grant, finds refs,
//! runs a command with values in env, a file and stdin; the output is cleaned, the file gone, no value in an argv, a
//! tool result or an audit row; a reviewer is refused.

use std::sync::{Arc, Mutex};

use overlord_db::testdb;
use overlord_node_proto::vault::Provider;
use overlord_testkit::World;
use serde_json::Value;

use crate::node::node_vault::fake::{FIXTURE_VALUES, FakeVaultWorld, OP_PASSWORD, OP_TOKEN};
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::remote::Routed;
use crate::rpc::remote::fake_node::{FakeCaps, FakeNode, link_fake_vault_node};
use crate::tests::verb_support;

const KEY: &str = "/test/workspace";
const LAPTOP: &str = "laptop";

/// Fields drop in order: the host before the world's dir that holds its socket.
struct Suite {
    _host: verb_support::Hosted,
    world: World,
    vault: FakeVaultWorld,
    node: FakeNode,
}

impl Suite {
    async fn new() -> Suite {
        let world = World::new();
        let vault = FakeVaultWorld::new();
        vault.platform.hold(Provider::OnePassword, OP_PASSWORD);
        let node = link_fake_vault_node(
            crate::node::link::Links::on_testdb(Arc::new(overlord_core::FixedClock::new(1_000.0))),
            Arc::new(Mutex::new(testdb())),
            LAPTOP,
            FakeCaps::FULL,
            &vault,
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
            vault,
            node,
        };
        assert_eq!(
            s.run("", &["init", "--project", KEY, "--main", "Lead"]).0,
            0
        );
        for (name, profile) in [("Ann", "worker"), ("Rex", "reviewer")] {
            let add = [
                "session",
                "add",
                "--profile",
                profile,
                "--project",
                KEY,
                "--name",
                name,
            ];
            assert_eq!(s.run("", &add).0, 0);
        }
        s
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

    /// Every `web_audit` row of `verb`: its outcome and detail.
    fn audit(&self, verb: &str) -> Vec<(String, String)> {
        let db = overlord_db::Db::open(
            &overlord_db::path_in(&self.world.state_dir()),
            &self.world.env,
        )
        .unwrap();
        db.conn()
            .prepare(
                "SELECT outcome, coalesce(detail, '') FROM web_audit WHERE verb = ? ORDER BY id",
            )
            .unwrap()
            .query_map([verb], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
}

fn holds_no_value(what: &str, text: &str) {
    for value in FIXTURE_VALUES.iter().chain([&OP_PASSWORD, &OP_TOKEN]) {
        assert!(!text.contains(value), "{what} holds {value}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_builder_grants_searches_and_runs_with_values_that_never_come_back() {
    let s = Suite::new().await;
    let granted = s.json(
        "Ann",
        &[
            "credential",
            "grant",
            "--duration",
            "1h",
            "--reason",
            "deploy the API",
        ],
    );
    assert_eq!(granted["node"], LAPTOP);
    assert_eq!(granted["provider"], "1password");
    assert_eq!(granted["reused"], false);
    let again = s.json(
        "Lead",
        &[
            "credential",
            "grant",
            "--provider",
            "1password",
            "--duration",
            "2h",
            "--reason",
            "x",
        ],
    );
    assert_eq!(
        (again["grant"].clone(), again["reused"].clone()),
        (granted["grant"].clone(), Value::Bool(true))
    );

    let found = s.json("Ann", &["credential", "search", "GitHub"]);
    holds_no_value("the search answer", &found.to_string());
    let refs: Vec<&str> = found["items"][0]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["ref"].as_str())
        .collect();
    assert!(refs.contains(&"op://Private/GitHub/token"), "{found}");

    let refused = s.run(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            "echo op://Private/GitHub/token",
            "--env",
            "T=op://Private/GitHub/token",
        ],
    );
    assert_ne!(refused.0, 0);
    assert!(
        refused
            .1
            .contains("refs go in env, file or stdin, never in the command"),
        "{}",
        refused.1
    );

    let cwd = tempfile::tempdir().unwrap();
    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            r#"echo "env=$GH_TOKEN"; echo "file=$(cat "$CREDS")"; echo "path=$CREDS"; read -r line; echo "stdin=$line""#,
            "--env",
            "GH_TOKEN=op://Private/GitHub/token",
            "--file",
            "CREDS=user={{op://Private/GitHub/username}}",
            "--stdin",
            "{{op://Private/GitHub/token}}",
            "--cwd",
            &cwd.path().to_string_lossy(),
        ],
    );
    assert_eq!(ran["exit_code"], 0, "{ran}");
    let stdout = ran["stdout"].as_str().unwrap();
    assert!(
        stdout.contains("env=[secret]\nfile=user=[secret]\n"),
        "{stdout}"
    );
    assert!(stdout.contains("stdin=[secret]"), "{stdout}");
    holds_no_value("the run's answer", &ran.to_string());
    let path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("path="))
        .unwrap();
    assert!(
        !std::path::Path::new(path).exists(),
        "the file is gone after the run"
    );

    let (code, out) = s.run("Rex", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0, "a reviewer never uses the vault: {out}");

    for verb in ["vault.grant", "vault.search", "vault.use"] {
        let rows = s.audit(verb);
        assert!(!rows.is_empty(), "no {verb} row");
        for (_, detail) in &rows {
            holds_no_value(verb, detail);
        }
    }
    let used = s.audit("vault.use");
    assert_eq!(used.last().unwrap().0, "ok", "{used:?}");
    assert!(
        used.last().unwrap().1.contains("op://Private/GitHub/token"),
        "the refs are audited: {used:?}"
    );
    holds_no_value("the fake CLIs' log", &s.vault.log());
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refs_with_spaces_and_a_one_time_password_run_in_the_session_s_own_directory() {
    let s = Suite::new().await;
    s.json(
        "Ann",
        &["credential", "grant", "--duration", "1h", "--reason", "aws"],
    );
    let found = s.json("Ann", &["credential", "search", "Sherpas"]);
    let fields = found["items"][0]["fields"].as_array().unwrap();
    let otp = fields
        .iter()
        .find(|f| f["type"] == "otp")
        .unwrap_or_else(|| panic!("no otp field: {found}"));
    assert_eq!(
        otp["ref"],
        "op://Loup Shared/AWS - Sherpas - Loup/one-time password"
    );

    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            r#"shape() { case $1 in otpauth*) echo seed ;; [0-9][0-9][0-9][0-9][0-9][0-9]) echo code ;; *) echo other ;; esac; }; echo "secret=$SECRET"; echo "otp=$(shape "$OTP")"; echo "by_id=$(shape "$(cat "$OTP_FILE")")"; echo "cwd=$(pwd -P)""#,
            "--env",
            "SECRET=op://Loup Shared/AWS - Sherpas - Loup/secret key",
            "--env",
            "OTP={{ op://Loup Shared/AWS - Sherpas - Loup/one-time password }}",
            "--file",
            "OTP_FILE=op://Loup Shared/awsl1/one-time password",
        ],
    );
    assert_eq!(ran["exit_code"], 0, "{ran}");
    let stdout = ran["stdout"].as_str().unwrap();
    assert!(stdout.contains("secret=[secret]\n"), "{stdout}");
    assert!(stdout.contains("otp=code\nby_id=code\n"), "{stdout}");
    assert!(
        !stdout.contains("otpauth") && !stdout.contains("OTPSEED"),
        "{stdout}"
    );
    let home = std::fs::canonicalize(s.world.state_dir().join("sessions").join("ann")).unwrap();
    assert!(
        stdout.contains(&format!("cwd={}\n", home.display())),
        "no cwd given: the run goes to Ann's own directory, {}: {stdout}",
        home.display()
    );
    let used = s.audit("vault.use");
    assert_eq!(used.last().unwrap().0, "ok", "{used:?}");
    holds_no_value("the fake CLIs' log", &s.vault.log());
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_binary_attachment_reaches_its_file_byte_for_byte_and_env_refuses_it() {
    let s = Suite::new().await;
    s.json(
        "Ann",
        &["credential", "grant", "--duration", "1h", "--reason", "p12"],
    );
    let out = tempfile::tempdir().unwrap();
    let copy = out.path().join("cert.p12");
    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            &format!(r#"cp "$P12" "{}"; cat "$P12""#, copy.display()),
            "--file",
            "P12=op://Loup Shared/awsl1/cert.p12",
        ],
    );
    assert_eq!(ran["exit_code"], 0, "{ran}");
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        (0..=255).collect::<Vec<u8>>(),
        "every byte 0x00-0xff as the vault holds it"
    );
    assert_eq!(
        ran["stdout"], "[secret]",
        "printed raw, it is masked: {ran}"
    );

    let (code, out) = s.run(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            "true",
            "--env",
            "P12=op://Loup Shared/awsl1/cert.p12",
        ],
    );
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("env P12: the value of op://Loup Shared/awsl1/cert.p12 is binary"),
        "{out}"
    );
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_grant_open_search_and_run_say_to_ask_for_one() {
    let s = Suite::new().await;
    let (code, out) = s.run("Ann", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0);
    assert!(
        out.contains("no vault grant is open: call credential_grant first"),
        "{out}"
    );
    let (code, out) = s.run(
        "Ann",
        &["credential", "grant", "--duration", "7h", "--reason", "x"],
    );
    assert_ne!(code, 0);
    assert!(out.contains("1h to 6h"), "{out}");
    s.node.task.abort();
}
