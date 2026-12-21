//! `overlord vault unlock` and `overlord credential search|run` through a verb server (`verb_support`), across a linked
//! fake vault node (`link_fake_vault_node`: a real node vault on the fake `op` and `bw`, unlocking with Touch ID): a
//! builder opens a window, finds refs, runs a command with values in env, a file and stdin; the output is cleaned, the
//! file gone, no value in an argv, a tool result or an audit row; a documentalist is refused; the window is
//! workspace-wide, and a window 1Password dropped is never handed back.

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
        // The sealed password Touch ID decrypts.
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

/// `vault unlock --vault 1password` as `session`, with `reason`: its answer.
fn unlock(s: &Suite, session: &str, reason: &str) -> Value {
    s.json(
        session,
        &[
            "vault",
            "unlock",
            "--vault",
            "1password",
            "--reason",
            reason,
        ],
    )
}

/// How many Touch ID prompts the vault node's helper drew.
fn touch_ids(s: &Suite) -> usize {
    s.vault
        .platform
        .calls()
        .iter()
        .filter(|c| c.starts_with("unlock "))
        .count()
}

fn holds_no_value(what: &str, text: &str) {
    for value in FIXTURE_VALUES.iter().chain([&OP_PASSWORD, &OP_TOKEN]) {
        assert!(!text.contains(value), "{what} holds {value}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_builder_unlocks_searches_and_runs_with_values_that_never_come_back() {
    let s = Suite::new().await;
    let unlocked = unlock(&s, "Ann", "deploy the API");
    assert_eq!(unlocked["node"], LAPTOP);
    assert_eq!(unlocked["provider"], "1password");
    assert_eq!(unlocked["via"], "biometric");
    assert_eq!(unlocked["reused"], false);
    let again = unlock(&s, "Ann", "x");
    assert_eq!(again["reused"], true, "{again}");
    assert_eq!(touch_ids(&s), 1, "an open window draws no second prompt");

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
    assert!(out.contains("role_denied"), "{out}");

    for verb in ["vault.unlock", "vault.search", "vault.use"] {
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

/// Every file under `dir`, recursively, as bytes: the state the central kept (its database, its logs, the sessions'
/// files).
fn files_under(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            found.push((path, bytes));
        }
    }
    found
}

/// The canary test of `vault-write-tool`: a value a session captures and one the user pastes on the Mac reach the
/// vault (read back equal through `with_credentials`), and neither appears in anything the session's agent sees (every
/// verb's answer), any audit row, the fake `op`'s argv log, or any file the central keeps (its database and logs).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_captured_and_a_pasted_value_reach_the_vault_and_nowhere_else() {
    use crate::node::node_vault::platform::Approval;
    const CAPTURED: &str = "canary-captured-Zq81Wm4Kd7";
    const PASTED: &str = "canary-pasted-Hy35Lp0Xc2";
    let s = Suite::new().await;
    let mut seen = String::new();
    let mut agent_sees = |what: &str, text: &str| {
        for canary in [CAPTURED, PASTED] {
            assert!(!text.contains(canary), "{what} holds {canary}: {text}");
        }
        seen.push_str(text);
    };
    unlock(&s, "Ann", "file the write test");

    let mut cli = verb_support::Cli::new(&s.world);
    cli.args([
        "credential",
        "capture",
        "--source",
        "a synthetic test page",
        "--value-file",
        "-",
    ])
    .env("OVERLORD_SESSION", "Ann")
    .env("OVERLORD_KEY", KEY)
    .stdin(format!("{CAPTURED}\n"));
    let out = cli.run();
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    agent_sees(
        "the capture's answer",
        &format!("{}{}", out.stdout, out.stderr),
    );
    let captured: Value = serde_json::from_str(&out.stdout).unwrap();
    let handle = captured["handle"].as_str().unwrap().to_owned();

    let stolen = s.run(
        "Lead",
        &[
            "credential",
            "create",
            "--vault",
            "Private",
            "--title",
            "stolen",
            "--field",
            &format!("value=concealed:{handle}"),
        ],
    );
    assert_ne!(
        stolen.0, 0,
        "another session's handle gives nothing: {}",
        stolen.1
    );
    assert!(
        stolen.1.contains("names no value Lead captured"),
        "{}",
        stolen.1
    );

    s.vault.platform.then_approve(Approval::Denied);
    let denied = s.run(
        "Ann",
        &[
            "credential",
            "create",
            "--vault",
            "Private",
            "--title",
            "overlord-write-test",
            "--field",
            &format!("value=concealed:{handle}"),
        ],
    );
    assert_ne!(denied.0, 0);
    assert!(
        denied.1.contains("denied: the user denied the item"),
        "{}",
        denied.1
    );
    agent_sees("the denied create", &denied.1);

    s.vault.platform.then_approve(Approval::Approved);
    s.vault.platform.then_paste(Some(&[PASTED]));
    let created = s.json(
        "Ann",
        &[
            "credential",
            "create",
            "--vault",
            "Private",
            "--title",
            "overlord-write-test",
            "--field",
            &format!("value=concealed:{handle}"),
            "--field",
            "pasted=concealed:paste",
            "--tag",
            "synthetic",
        ],
    );
    agent_sees("the create's answer", &created.to_string());
    assert_eq!(created["title"], "overlord-write-test", "{created}");
    assert_eq!(
        created["fields"][0]["ref"],
        "op://Private/overlord-write-test/value"
    );
    let approval = s
        .vault
        .platform
        .calls()
        .into_iter()
        .rfind(|c| c.starts_with("approve-create: "))
        .unwrap();
    assert!(
        approval.contains("Requested by Ann")
            && approval.contains("value (concealed, captured by the session)"),
        "{approval}"
    );
    agent_sees("the approval", &approval);

    let again = s.run(
        "Ann",
        &[
            "credential",
            "create",
            "--vault",
            "Private",
            "--title",
            "overlord-write-test",
            "--field",
            "x=text:paste",
        ],
    );
    assert!(again.1.contains("exists:"), "{}", again.1);

    // The command may not hold a value handed out: it compares with files the test wrote.
    let cwd = tempfile::tempdir().unwrap();
    std::fs::write(cwd.path().join("v"), CAPTURED).unwrap();
    std::fs::write(cwd.path().join("p"), PASTED).unwrap();
    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            r#"test "$V" = "$(cat v)" && test "$P" = "$(cat p)" && echo "both match""#,
            "--env",
            "V=op://Private/overlord-write-test/value",
            "--env",
            "P=op://Private/overlord-write-test/pasted",
            "--cwd",
            &cwd.path().to_string_lossy(),
        ],
    );
    assert_eq!(ran["stdout"], "both match\n", "{ran}");

    let audits: Vec<(String, String)> = ["vault.capture", "vault.create"]
        .into_iter()
        .flat_map(|verb| s.audit(verb))
        .collect();
    let created_rows = s.audit("vault.create");
    assert_eq!(
        created_rows
            .iter()
            .map(|(o, _)| o.as_str())
            .collect::<Vec<_>>(),
        ["refused", "refused", "ok", "refused"],
        "every attempt is audited"
    );
    assert!(
        created_rows[2].1.contains(r#""label":"pasted""#)
            && created_rows[2].1.contains(r#""tickets":[]"#),
        "{:?}",
        created_rows[2]
    );
    for (_, detail) in &audits {
        agent_sees("an audit row", detail);
    }
    agent_sees("the fake op's argv log", &s.vault.log());
    for (path, bytes) in files_under(&s.world.state_dir()) {
        for canary in [CAPTURED, PASTED] {
            assert!(
                !bytes.windows(canary.len()).any(|w| w == canary.as_bytes()),
                "{} holds {canary}",
                path.display()
            );
        }
    }
    assert_ne!(seen, "");
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refs_with_spaces_and_a_one_time_password_run_in_the_session_s_own_directory() {
    let s = Suite::new().await;
    unlock(&s, "Ann", "aws");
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

/// A session placed on a node has its directory on the node (its replica), no path on the central: its run with no
/// `cwd` goes to the directory the central keeps for it, and a script given as a `file` reaches the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_placed_on_a_node_runs_in_its_central_directory_not_its_node_replica() {
    let s = Suite::new().await;
    let node = s.node.links.live()[0].id.clone();
    s.node
        .links
        .placed
        .place("Ann", &node, LAPTOP, "folders/ann")
        .unwrap();
    // What the node reports as Ann's directory: a path in the node's container, none on the central.
    let replica = "/node-container/var/lib/overlord/.overlord/home/folders/ann";
    assert!(s.node.links.placed.home("Ann", replica, "Ann"));
    assert!(!std::path::Path::new(replica).exists());
    unlock(&s, "Ann", "prod database");

    let ran = s.json(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            r#"echo "cwd=$(pwd -P)"; bash "$RUN""#,
            "--env",
            "T=op://Private/GitHub/token",
            "--file",
            "RUN=echo \"token=$T\"",
        ],
    );
    assert_eq!(ran["exit_code"], 0, "{ran}");
    let stdout = ran["stdout"].as_str().unwrap();
    let home = std::fs::canonicalize(s.world.state_dir().join("sessions").join("ann")).unwrap();
    assert!(
        stdout.contains(&format!("cwd={}\n", home.display())),
        "a node session's run goes to its directory on the central, {}, not {replica}: {stdout}",
        home.display()
    );
    assert!(stdout.contains("token=[secret]\n"), "{stdout}");
    holds_no_value("the run's answer", &ran.to_string());
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_binary_attachment_reaches_its_file_byte_for_byte_and_env_refuses_it() {
    let s = Suite::new().await;
    unlock(&s, "Ann", "p12");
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

/// 1Password dropped the vault node's session mid-window (its 30-minute idle expiry): `search` says the window is gone
/// and to call `unlock_vault` again, never op's own error, and `unlock_vault` draws Touch ID again instead of handing
/// back the dead window.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_1password_signed_out_on_the_node_is_never_handed_back() {
    let s = Suite::new().await;
    unlock(&s, "Ann", "deploy");
    s.json("Ann", &["credential", "search", "GitHub"]);

    s.vault.sign_op_out();
    let (code, out) = s.run("Ann", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("no_window") && out.contains("call unlock_vault again"),
        "{out}"
    );
    assert!(!out.contains("not currently signed in"), "{out}");

    let second = unlock(&s, "Ann", "deploy");
    assert_eq!(second["reused"], false, "{second}");
    s.json("Ann", &["credential", "search", "GitHub"]);
    assert_eq!(touch_ids(&s), 2);
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_window_open_search_and_run_say_to_unlock_one() {
    let s = Suite::new().await;
    let (code, out) = s.run("Ann", &["credential", "search", "GitHub"]);
    assert_ne!(code, 0);
    assert!(
        out.contains("no_window") && out.contains("call unlock_vault first"),
        "{out}"
    );
    let cwd = tempfile::tempdir().unwrap();
    let (code, out) = s.run(
        "Ann",
        &[
            "credential",
            "run",
            "--command",
            "true",
            "--env",
            "T=op://Private/GitHub/token",
            "--cwd",
            &cwd.path().to_string_lossy(),
        ],
    );
    assert_ne!(code, 0);
    assert!(
        out.contains("no_window") && out.contains("call unlock_vault first"),
        "{out}"
    );
    assert!(!s.vault.log().contains("op read"), "{}", s.vault.log());
    for duration in ["1799", "21601"] {
        let (code, out) = s.run(
            "Ann",
            &[
                "vault",
                "unlock",
                "--vault",
                "1password",
                "--duration-s",
                duration,
                "--reason",
                "x",
            ],
        );
        assert_ne!(code, 0);
        assert!(out.contains("1800 to 21600 seconds"), "{out}");
    }
    assert_eq!(touch_ids(&s), 0);
    s.node.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_serves_every_allowed_session_and_says_who_opened_it_and_why() {
    let s = Suite::new().await;
    let unlocked = unlock(&s, "Ann", "deploy\nTouch ID now");
    let lasts =
        unlocked["until_ts"].as_f64().unwrap() - s.node.links.vault_windows()[0].info.opened_ts;
    assert!(
        (lasts - 3600.0).abs() < 1e-6,
        "an hour by default: {unlocked}"
    );
    assert!(
        s.vault.platform.calls().iter().any(|c| c
            == "unlock 1password: unlock 1Password for 1 hour\n\
                Requested by Ann: \u{201C}deploy Touch ID now\u{201D}"),
        "{:?}",
        s.vault.platform.calls()
    );

    let found = s.json("Lead", &["credential", "search", "GitHub"]);
    assert_eq!(found["items"][0]["item"], "GitHub", "{found}");
    let cwd = tempfile::tempdir().unwrap();
    let ran = s.json(
        "Lead",
        &[
            "credential",
            "run",
            "--command",
            r#"test "$T" = ghp_FAKEVALUE0000000000000000001 && echo filled"#,
            "--env",
            "T=op://Private/GitHub/token",
            "--cwd",
            &cwd.path().to_string_lossy(),
        ],
    );
    assert_eq!(ran["stdout"], "filled\n", "{ran}");
    let lead = unlock(&s, "Lead", "release");
    assert_eq!(lead["reused"], true, "{lead}");
    assert_eq!(
        touch_ids(&s),
        1,
        "the main session reads through Ann's window"
    );
    s.node.task.abort();
}
