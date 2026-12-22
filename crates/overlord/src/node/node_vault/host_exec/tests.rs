#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The vault node's half of `host_exec`: the helper request it builds (argv on stdin, never in the helper's argv), the
//! helper answer it reads, and what the node itself refuses or advertises.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use overlord_node_proto::Body;
use overlord_node_proto::host_exec::{
    CAPABILITY_HOST_EXEC, HostExecAnswer, HostExecBody, HostExecCall, HostExecMode,
    HostExecRefusal, HostExecResultBody,
};
use overlord_node_proto::vault::Authenticate;
use tokio::sync::mpsc;

use super::super::fake::{FakeVaultWorld, Sent};
use super::super::platform::{HelperCapabilities, HelperRun};
use super::{HostExecRequest, parse_lock, parse_reply};

fn b64(text: &str) -> String {
    BASE64.encode(text)
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "parse_reply takes what the helper call answers: None is no answer"
)]
fn run(code: i32, stdout: &str) -> Option<HelperRun> {
    Some(HelperRun {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: "helper words".to_owned(),
    })
}

fn reply(outcome: &str, mode: &str, extra: &[(&str, &str)]) -> String {
    let mut fields = vec![
        ("outcome", outcome.to_owned()),
        ("mode", mode.to_owned()),
        ("until", "0".to_owned()),
        ("exit", String::new()),
        ("killed", "0".to_owned()),
        ("duration-ms", "0".to_owned()),
        ("stdout-truncated", "0".to_owned()),
        ("stderr-truncated", "0".to_owned()),
        ("stdout", String::new()),
        ("stderr", String::new()),
        ("detail", String::new()),
    ];
    for (key, value) in extra {
        if let Some(field) = fields.iter_mut().find(|(k, _)| k == key) {
            field.1 = (*value).to_owned();
        }
    }
    let mut text = "overlord-host-exec/1\n".to_owned();
    for (key, value) in fields {
        text.push_str(key);
        text.push(' ');
        text.push_str(&value);
        text.push('\n');
    }
    text
}

#[test]
fn the_argv_travels_on_stdin_nul_terminated_and_never_in_the_helper_s_arguments() {
    let argv = vec![
        "/bin/echo".to_owned(),
        "a b".to_owned(),
        "; touch pwned".to_owned(),
        String::new(),
    ];
    let request = HostExecRequest {
        argv: &argv,
        cwd: Some("/Users/loup/code"),
        timeout_s: 30,
        mode: HostExecMode::Grant30m,
        who: "session:Lead",
    };
    assert_eq!(
        request.args(),
        [
            "host-exec",
            "--mode",
            "grant-30m",
            "--who",
            "session:Lead",
            "--timeout",
            "30",
            "--cwd",
            "/Users/loup/code"
        ]
    );
    assert_eq!(request.stdin(), b"/bin/echo\0a b\0; touch pwned\0\0");
    assert_eq!(request.within().as_secs(), 120 + 30 + 5);
}

#[test]
fn a_ran_reply_reads_as_ran_with_its_output_exit_code_and_window() {
    let answer = parse_reply(run(
        0,
        &reply(
            "ran",
            "grant-30m",
            &[
                ("until", "1797780000"),
                ("exit", "3"),
                ("killed", "0"),
                ("duration-ms", "41"),
                ("stdout", &b64("ProductName: macOS\n")),
                ("stderr", &b64("warning\n")),
                ("stdout-truncated", "1"),
            ],
        ),
    ));
    assert_eq!(
        answer,
        HostExecAnswer::Ran {
            mode: HostExecMode::Grant30m,
            window_until_ts: Some(1_797_780_000.0),
            exit_code: 3,
            timed_out: false,
            stdout: "ProductName: macOS\n".to_owned(),
            stdout_truncated: true,
            stderr: "warning\n".to_owned(),
            stderr_truncated: false,
            duration_ms: 41,
        }
    );
}

#[test]
fn a_command_stopped_at_its_timeout_reads_as_timed_out_with_exit_124() {
    let answer = parse_reply(run(
        0,
        &reply(
            "ran",
            "never-ask",
            &[("exit", "124"), ("killed", "1"), ("duration-ms", "1000")],
        ),
    ));
    assert!(
        matches!(
            answer,
            HostExecAnswer::Ran {
                exit_code: 124,
                timed_out: true,
                window_until_ts: None,
                ..
            }
        ),
        "{answer:?}"
    );
}

#[test]
fn each_refusal_outcome_reads_as_its_code_with_the_mac_s_words() {
    for (outcome, code) in [
        ("denied", HostExecRefusal::Denied),
        ("timed-out", HostExecRefusal::TimedOut),
        ("off", HostExecRefusal::Off),
        ("unavailable", HostExecRefusal::Unavailable),
        ("invalid", HostExecRefusal::Invalid),
    ] {
        let answer = parse_reply(run(
            0,
            &reply(outcome, "ask", &[("detail", &b64("the user said no"))]),
        ));
        assert_eq!(
            answer,
            HostExecAnswer::Refused {
                code,
                mode: Some(HostExecMode::Ask),
                detail: "the user said no".to_owned(),
            },
            "{outcome}"
        );
    }
}

#[test]
fn no_answer_a_failed_helper_or_an_unreadable_reply_is_unavailable_and_64_is_invalid() {
    let code_of = |answer: HostExecAnswer| match answer {
        HostExecAnswer::Refused { code, detail, .. } => (code, detail),
        other => panic!("not refused: {other:?}"),
    };
    assert_eq!(code_of(parse_reply(None)).0, HostExecRefusal::Unavailable);
    let (code, detail) = code_of(parse_reply(run(64, "")));
    assert_eq!(code, HostExecRefusal::Invalid);
    assert!(detail.contains("helper words"), "{detail}");
    assert_eq!(
        code_of(parse_reply(run(4, ""))).0,
        HostExecRefusal::Unavailable
    );
    for bad in [
        "not the magic\n".to_owned(),
        reply("exploded", "ask", &[]),
        reply("ran", "sometimes", &[("exit", "0")]),
        reply("ran", "ask", &[("exit", "0"), ("stdout", "%%%")]),
        "overlord-host-exec/1\noutcome ran\n".to_owned(),
    ] {
        let (code, detail) = code_of(parse_reply(run(0, &bad)));
        assert_eq!(code, HostExecRefusal::Unavailable, "{bad}");
        assert!(detail.contains("does not read"), "{detail}");
    }
}

#[test]
fn a_lock_reads_as_locked_once_the_helper_exits_0() {
    assert_eq!(parse_lock(run(0, "locked\n")), HostExecAnswer::Locked);
    assert!(matches!(
        parse_lock(run(64, "")),
        HostExecAnswer::Refused {
            code: HostExecRefusal::Unavailable,
            ..
        }
    ));
}

#[test]
fn the_helper_s_capabilities_carry_its_host_exec_floor_and_an_older_helper_s_none_is_off() {
    let caps = HelperCapabilities::parse(r#"{"biometric":true,"host_exec":"grant-30m"}"#).unwrap();
    assert_eq!(caps.host_exec, HostExecMode::Grant30m);
    let caps = HelperCapabilities::parse(r#"{"biometric":true}"#).unwrap();
    assert_eq!(caps.host_exec, HostExecMode::Off);
    let caps = HelperCapabilities::parse(r#"{"host_exec":"always"}"#).unwrap();
    assert_eq!(caps.host_exec, HostExecMode::Off);
}

fn run_call(mode: HostExecMode) -> HostExecCall {
    HostExecCall::Run {
        argv: vec!["sw_vers".to_owned()],
        cwd: None,
        timeout_s: 30,
        mode,
        who: "session:Lead".to_owned(),
    }
}

fn floor(world: &FakeVaultWorld, floor: Option<HostExecMode>) {
    world
        .platform
        .set_capabilities(floor.map(|host_exec| HelperCapabilities {
            biometric: true,
            host_exec,
            ..HelperCapabilities::default()
        }));
}

#[tokio::test]
async fn the_vault_node_advertises_host_exec_only_when_its_mac_s_floor_is_not_off() {
    let world = FakeVaultWorld::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    for (set, advertised) in [
        (None, false),
        (Some(HostExecMode::Off), false),
        (Some(HostExecMode::Ask), true),
        (Some(HostExecMode::NeverAsk), true),
    ] {
        floor(&world, set);
        let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx.clone())));
        vault.probe().await;
        let caps = vault.facts().capabilities;
        assert_eq!(
            caps.iter().any(|c| c == CAPABILITY_HOST_EXEC),
            advertised,
            "{set:?}: {caps:?}"
        );
    }
    // An SSH vault node has no Mac helper: never.
    let vault = world.vault_node(Authenticate::Ssh, Arc::new(Sent(tx)));
    vault.probe().await;
    assert!(
        !vault
            .facts()
            .capabilities
            .iter()
            .any(|c| c == CAPABILITY_HOST_EXEC)
    );
}

#[tokio::test]
async fn a_busy_probe_retries_without_advertising_unknown_or_authorizing_cached_capabilities() {
    use std::time::Duration;

    use crate::node::node_vault::{PROBE_BUSY_RETRY, PROBE_EVERY};

    async fn sleeps_until(world: &FakeVaultWorld, deadline: Duration) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while world.clock.deadlines() != [deadline] {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the capability probe must schedule its next read");
    }

    let world = FakeVaultWorld::new();
    floor(&world, Some(HostExecMode::Ask));
    world.platform.set_probe_busy(true);
    let (tx, _rx) = mpsc::unbounded_channel();
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    let probes = tokio::spawn(Arc::clone(&vault).run_probes());

    sleeps_until(&world, PROBE_BUSY_RETRY).await;
    assert_eq!(vault.facts().capabilities, Vec::<String>::new());

    world.platform.set_probe_busy(false);
    world.clock.advance(PROBE_BUSY_RETRY);
    let busy_at = PROBE_BUSY_RETRY + PROBE_EVERY;
    sleeps_until(&world, busy_at).await;
    let verified = vault.facts().capabilities;
    assert!(verified.iter().any(|c| c == CAPABILITY_HOST_EXEC));
    assert!(verified.iter().any(|c| c == "vault:bitwarden"));

    world.platform.set_probe_busy(true);
    world.clock.advance(PROBE_EVERY);
    sleeps_until(&world, busy_at + PROBE_BUSY_RETRY).await;
    assert_eq!(vault.facts().capabilities, verified);
    assert!(matches!(
        vault.host_exec(&run_call(HostExecMode::Ask)).await,
        HostExecAnswer::Refused { code: HostExecRefusal::Unavailable, detail, .. }
            if detail.contains("busy")
    ));
    assert!(
        !world
            .platform
            .calls()
            .iter()
            .any(|c| c.starts_with("host-exec"))
    );

    world.platform.set_probe_busy(false);
    floor(&world, Some(HostExecMode::Off));
    world.clock.advance(PROBE_BUSY_RETRY);
    let absence_at = busy_at + PROBE_BUSY_RETRY + PROBE_EVERY;
    sleeps_until(&world, absence_at).await;
    let recovered = vault.facts().capabilities;
    assert!(!recovered.iter().any(|c| c == CAPABILITY_HOST_EXEC));
    assert!(recovered.iter().any(|c| c == "vault:bitwarden"));

    floor(&world, None);
    world.clock.advance(PROBE_EVERY);
    sleeps_until(&world, absence_at + PROBE_EVERY).await;
    assert_eq!(vault.facts().capabilities, Vec::<String>::new());
    probes.abort();
    assert!(probes.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn a_definitive_probe_failure_revokes_capabilities_without_waiting_for_account_discovery() {
    let world = FakeVaultWorld::new();
    floor(&world, Some(HostExecMode::Ask));
    let (tx, _rx) = mpsc::unbounded_channel();
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    vault.probe().await;
    assert!(
        vault
            .facts()
            .capabilities
            .iter()
            .any(|c| c == CAPABILITY_HOST_EXEC)
    );
    let previous_cli_calls = world.log();

    floor(&world, None);
    vault.probe().await;

    assert_eq!(world.log(), previous_cli_calls);
    assert_eq!(vault.facts().capabilities, Vec::<String>::new());
    let previous_helper_calls = world.platform.calls();
    assert!(matches!(
        vault.host_exec(&run_call(HostExecMode::Ask)).await,
        HostExecAnswer::Refused {
            code: HostExecRefusal::Unavailable,
            ..
        }
    ));
    assert_eq!(world.platform.calls(), previous_helper_calls);
}

#[tokio::test]
async fn the_vault_node_asks_its_helper_with_the_central_s_mode_and_answers_on_the_uplink() {
    let world = FakeVaultWorld::new();
    floor(&world, Some(HostExecMode::NeverAsk));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    vault.probe().await;
    let ran = HostExecAnswer::Ran {
        mode: HostExecMode::Ask,
        window_until_ts: None,
        exit_code: 0,
        timed_out: false,
        stdout: "macOS".to_owned(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: 5,
    };
    world.platform.then_host_exec(ran.clone());
    vault.handle_host_exec(HostExecBody {
        request: "r1".to_owned(),
        call: run_call(HostExecMode::Ask),
    });
    let Some(Body::HostExecResult(HostExecResultBody { request, answer })) = rx.recv().await else {
        panic!("no host_exec_result");
    };
    assert_eq!((request.as_str(), answer), ("r1", ran));
    assert!(
        world.platform.calls().contains(
            &"host-exec --mode ask --who session:Lead --timeout 30 -- sw_vers".to_owned()
        ),
        "{:?}",
        world.platform.calls()
    );
}

#[tokio::test]
async fn the_vault_node_refuses_before_its_helper_an_off_mode_a_mac_floor_off_no_helper_or_a_bad_argv()
 {
    let world = FakeVaultWorld::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    let refused_code = |answer: HostExecAnswer| match answer {
        HostExecAnswer::Refused { code, .. } => code,
        other => panic!("not refused: {other:?}"),
    };

    floor(&world, Some(HostExecMode::Ask));
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx.clone())));
    vault.probe().await;
    assert_eq!(
        refused_code(vault.host_exec(&run_call(HostExecMode::Off)).await),
        HostExecRefusal::Off
    );
    let bad = HostExecCall::Run {
        argv: Vec::new(),
        cwd: None,
        timeout_s: 30,
        mode: HostExecMode::Ask,
        who: "user".to_owned(),
    };
    assert_eq!(
        refused_code(vault.host_exec(&bad).await),
        HostExecRefusal::Invalid
    );

    floor(&world, Some(HostExecMode::Off));
    vault.probe().await;
    assert_eq!(
        refused_code(vault.host_exec(&run_call(HostExecMode::NeverAsk)).await),
        HostExecRefusal::Off
    );

    floor(&world, None);
    vault.probe().await;
    assert_eq!(
        refused_code(vault.host_exec(&run_call(HostExecMode::Ask)).await),
        HostExecRefusal::Unavailable
    );
    assert!(
        !world
            .platform
            .calls()
            .iter()
            .any(|c| c.starts_with("host-exec ")),
        "{:?}",
        world.platform.calls()
    );
    assert_eq!(
        vault
            .host_exec(&HostExecCall::Lock {
                who: "user".to_owned()
            })
            .await,
        HostExecAnswer::Locked
    );
}
