//! `overlord credential grant|search|run` through a verb server (`verb_support`), across a linked fake node holding a
//! vault (`link_fake_vault_node`: a real node vault on the fake `op` and `bw`): a builder opens a grant, finds refs,
//! runs a command with values in env, a file and stdin; the output is cleaned, the file gone, no value in an argv, a
//! tool result or an audit row; a documentalist is refused; another session never uses the grant, and nothing outside its
//! items is found or read.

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
        for (name, profile) in [("Ann", "worker"), ("Rex", "documentalist")] {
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
            "--items",
            "GitHub",
            "--duration",
            "1h",
            "--reason",
            "deploy the API",
        ],
    );
    assert_eq!(granted["node"], LAPTOP);
    assert_eq!(granted["provider"], "1password");
    assert_eq!(granted["items"], serde_json::json!(["GitHub"]));
    assert_eq!(granted["reused"], false);
    let again = s.json(
        "Ann",
        &[
            "credential",
            "grant",
            "--provider",
            "1password",
            "--items",
            "github",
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
    assert_ne!(code, 0, "a documentalist never uses the vault: {out}");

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
        &[
            "credential",
            "grant",
            "--items",
            "AWS - Sherpas - Loup",
            "--duration",
            "1h",
            "--reason",
            "aws",
        ],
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
async fn a_grant_naming_its_items_by_ref_finds_and_fills_those_refs() {
    let s = Suite::new().await;
    let grant = |s: &Suite| {
        s.json(
            "Ann",
            &[
                "credential",
                "grant",
                "--items",
                "op://Loup Shared/AWS - Sherpas - Loup/secret key",
                "--items",
                "op://Loup Shared/AWS - Sherpas - Loup/one-time password",
                "--duration",
                "1h",
                "--reason",
                "aws",
            ],
        )
    };
    let granted = grant(&s);
    assert_eq!(granted["reused"], false, "{granted}");
    assert_eq!(
        granted["items"],
        serde_json::json!(["Loup Shared/AWS - Sherpas - Loup"]),
        "{granted}"
    );
    let found = s.json("Ann", &["credential", "search", "AWS"]);
    assert_eq!(found["items"][0]["item"], "AWS - Sherpas - Loup", "{found}");
    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            r#"test "$SECRET" = aws-loup-secret-FAKE-55 && echo filled"#,
            "--env",
            "SECRET=op://Loup Shared/AWS - Sherpas - Loup/secret key",
        ],
    );
    assert_eq!(ran["exit_code"], 0, "{ran}");
    assert_eq!(ran["stdout"], "filled\n", "{ran}");
    let again = grant(&s);
    assert_eq!(again["reused"], true, "{again}");
    assert_eq!(again["grant"], granted["grant"]);
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_binary_attachment_reaches_its_file_byte_for_byte_and_env_refuses_it() {
    let s = Suite::new().await;
    s.json(
        "Ann",
        &[
            "credential",
            "grant",
            "--items",
            "Loup Shared/awsl1",
            "--duration",
            "1h",
            "--reason",
            "p12",
        ],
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

/// 1Password dropped the node's session mid-grant (its 30-minute idle expiry): `search` says the grant expired on the
/// node and to call `credential_grant` again, never op's own error, and `credential_grant` has the user approve a new
/// grant instead of handing back the dead one, also while the central still lists it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grant_1password_signed_out_on_the_node_is_never_handed_back() {
    let s = Suite::new().await;
    let grant = [
        "credential",
        "grant",
        "--items",
        "GitHub",
        "--duration",
        "1h",
        "--reason",
        "deploy",
    ];
    let first = s.json("Ann", &grant);
    s.json("Ann", &["credential", "search", "GitHub"]);

    s.vault.sign_op_out();
    let (code, out) = s.run("Ann", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("call credential_grant again") && out.contains("expired on laptop"),
        "{out}"
    );
    assert!(!out.contains("not currently signed in"), "{out}");

    let second = s.json("Ann", &grant);
    assert_eq!(second["reused"], false, "{second}");
    assert_ne!(second["grant"], first["grant"]);
    s.json("Ann", &["credential", "search", "GitHub"]);

    s.vault.sign_op_out();
    let third = s.json("Ann", &grant);
    assert_eq!(third["reused"], false, "{third}");
    assert_ne!(third["grant"], second["grant"]);
    s.json("Ann", &["credential", "search", "GitHub"]);
    let approvals = s
        .vault
        .platform
        .calls()
        .iter()
        .filter(|c| c.starts_with("approve"))
        .count();
    assert_eq!(approvals, 3);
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
    for duration in ["7h", "4m"] {
        let (code, out) = s.run(
            "Ann",
            &[
                "credential",
                "grant",
                "--items",
                "GitHub",
                "--duration",
                duration,
                "--reason",
                "x",
            ],
        );
        assert_ne!(code, 0);
        assert!(out.contains("5m to 360m"), "{out}");
    }
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grant_is_its_session_s_alone_and_covers_only_its_items() {
    let s = Suite::new().await;
    let granted = s.json(
        "Ann",
        &[
            "credential",
            "grant",
            "--items",
            "GitHub",
            "--reason",
            "deploy\nTouch ID now",
        ],
    );
    let ann = granted["grant"].as_str().unwrap().to_owned();
    let lasts = granted["until_ts"].as_f64().unwrap() - granted["opened_ts"].as_f64().unwrap();
    assert!(
        (lasts - 900.0).abs() < 1e-6,
        "15 minutes by default: {granted}"
    );
    assert!(
        s.vault.platform.calls().iter().any(|c| c
            == "approve 1password: unlock 1Password for 15 minutes\n\
                Requested by Ann: \u{201C}deploy Touch ID now\u{201D}\n\
                Items: GitHub"),
        "{:?}",
        s.vault.platform.calls()
    );

    let (code, out) = s.run("Lead", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0);
    assert!(
        out.contains("no vault grant is open: call credential_grant first"),
        "{out}"
    );
    let (code, out) = s.run("Lead", &["credential", "search", "GitHub", "--grant", &ann]);
    assert_ne!(code, 0);
    assert!(
        out.contains(&format!("no vault grant {ann} is open")),
        "{out}"
    );
    let cwd = tempfile::tempdir().unwrap();
    let (code, out) = s.run(
        "Lead",
        &[
            "credential",
            "run",
            "--command",
            "true",
            "--env",
            "T=op://Private/GitHub/token",
            "--grant",
            &ann,
            "--cwd",
            &cwd.path().to_string_lossy(),
        ],
    );
    assert_ne!(code, 0);
    assert!(
        out.contains(&format!("no vault grant {ann} is open")),
        "{out}"
    );
    assert!(!s.vault.log().contains("op read"), "{}", s.vault.log());

    let lead = s.json(
        "Lead",
        &[
            "credential",
            "grant",
            "--items",
            "GitHub",
            "--reason",
            "release",
        ],
    );
    assert_eq!(lead["reused"], false, "{lead}");
    assert_ne!(lead["grant"], granted["grant"]);
    let approvals = s
        .vault
        .platform
        .calls()
        .iter()
        .filter(|c| c.starts_with("approve"))
        .count();
    assert_eq!(approvals, 2, "the main session's grant is approved again");

    let found = s.json("Ann", &["credential", "search", "AWS"]);
    assert_eq!(found["items"], serde_json::json!([]), "{found}");
    let (code, out) = s.run(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            "true",
            "--env",
            "S=op://Work/AWS prod/secret",
        ],
    );
    assert_ne!(code, 0);
    assert!(out.contains("outside the grant's items"), "{out}");
    assert!(!s.vault.log().contains("op read"), "{}", s.vault.log());
    s.node.task.abort();
}
