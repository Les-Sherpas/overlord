//! `overlord lavish`'s wrapper: the design block around lavish's guidance, pass-through, help, refusals, against a fake
//! `Exec` standing in for node running lavish's cli; and once through `run` with a real process, to prove lavish gets a
//! cleared environment.

use crate::tests::lavish_support;

use crate::cli::lavish::run_with;
use crate::lavish::wrapper::{DESIGN_BLOCK, HELP_PREAMBLE};
use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_testkit::World;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

struct Host {
    world: World,
    env: Env,
}

fn host() -> Host {
    let world = World::new();
    let env = lavish_support::lavish_root(&world);
    Host { world, env }
}

fn go(host: &Host, exec: &FakeExec, args: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&host.env, exec, &words(args), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn node() -> FakeExec {
    FakeExec::new().on("--version", Ran::ok("v26.13.1\n"))
}

fn lavish_calls(exec: &FakeExec) -> Vec<overlord_core::exec::Call> {
    exec.calls()
        .into_iter()
        .filter(|c| c.argv.iter().any(|a| a.ends_with("cli.mjs")))
        .collect()
}

fn state_of(call: &overlord_core::exec::Call) -> String {
    let overlord_core::exec::CallEnv::Add(vars) = &call.env;
    vars["LAVISH_AXI_STATE_DIR"].clone()
}

#[test]
fn design_prints_the_block_a_rule_then_lavishs_own_guidance_unchanged() {
    let host = host();
    let exec = node().on("cli.mjs design", Ran::ok("design:\n  summary: lavish's\n"));
    let (code, out, err) = go(&host, &exec, &["design"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with(DESIGN_BLOCK.trim_end()), "{out}");
    assert!(
        out.ends_with("\n\n---\n\ndesign:\n  summary: lavish's\n"),
        "{out}"
    );
    let calls = lavish_calls(&exec);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].argv[2..], ["design"]);
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert_eq!(vars["LAVISH_AXI_NO_OPEN"], "1");
    assert_eq!(vars["LAVISH_AXI_TELEMETRY"], "0");
    // No state of the client's own: a throwaway directory, gone after the run.
    let state = state_of(&calls[0]);
    assert!(
        !state.ends_with("/lavish") && !std::path::Path::new(&state).exists(),
        "{state}"
    );
}

#[test]
fn a_playbook_takes_its_id_and_a_failing_lavish_prints_alone_with_its_code() {
    let host = host();
    let exec = node()
        .on(
            "cli.mjs playbook input",
            Ran::ok("playbook:\n  id: input\n"),
        )
        .on(
            "cli.mjs playbook nope",
            Ran {
                code: 1,
                out: String::new(),
                err: "error: unknown playbook\n".into(),
                ..Ran::code(1)
            },
        );
    let (code, out, _) = go(&host, &exec, &["playbook", "input"]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with("# Overlord's look") && out.ends_with("playbook:\n  id: input\n"),
        "{out}"
    );
    let (code, out, err) = go(&host, &exec, &["playbook", "nope"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (1, "", "error: unknown playbook\n")
    );
}

#[test]
fn export_and_libraries_pass_through_unchanged_and_libraries_keeps_the_state_dir() {
    let host = host();
    let exec = node()
        .on(
            "cli.mjs export",
            Ran::ok("export:\n  output: /tmp/x.html\n"),
        )
        .on(
            "cli.mjs libraries",
            Ran::ok("libraries: []\n").with_err("note\n"),
        );
    let (code, out, err) = go(&host, &exec, &["export", "a.html", "--out", "/tmp/x.html"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "export:\n  output: /tmp/x.html\n", "")
    );
    let (code, out, err) = go(&host, &exec, &["libraries"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "libraries: []\n", "note\n")
    );
    let calls = lavish_calls(&exec);
    assert_eq!(
        calls[0].argv[2..],
        ["export", "a.html", "--out", "/tmp/x.html"]
    );
    assert!(!state_of(&calls[0]).ends_with("/lavish"));
    assert!(
        state_of(&calls[1]).starts_with(&host.world.state_dir().to_string_lossy().into_owned())
    );
    assert!(state_of(&calls[1]).ends_with("/lavish"));
}

#[test]
fn help_is_the_preamble_then_lavishs_help_for_the_command() {
    let host = host();
    let exec = node()
        .on("cli.mjs --help", Ran::ok("bin: lavish-axi\n"))
        .on("cli.mjs poll --help", Ran::ok("Usage: lavish-axi poll\n"));
    let (code, out, _) = go(&host, &exec, &["--help"]);
    assert_eq!(code, 0);
    assert_eq!(out, format!("{HELP_PREAMBLE}bin: lavish-axi\n"));
    let (_, out, _) = go(&host, &exec, &["poll", "--help"]);
    assert_eq!(out, format!("{HELP_PREAMBLE}Usage: lavish-axi poll\n"));
}

#[test]
fn what_overlord_replaces_exits_2_without_running_node() {
    let host = host();
    for (args, says) in [
        (
            &["poll", "a.html"][..],
            "Overlord delivers the user's feedback as messages in your chat; answer there.",
        ),
        (
            &["reply", "a.html"],
            "Overlord delivers the user's feedback",
        ),
        (&["share", "a.html"], "third-party host"),
        (&["stop"], "overlordd runs the server"),
        (&["setup", "hooks"], "hooks are not used"),
    ] {
        let exec = node();
        let (code, out, err) = go(&host, &exec, args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert!(
            err.starts_with("overlord lavish: ") && err.contains(says),
            "{err}"
        );
        assert!(exec.calls().is_empty(), "{args:?} ran something");
    }
}

#[test]
fn a_missing_install_says_to_run_doctor() {
    let host = host();
    let (code, out, err) = go(
        &Host {
            env: Env::empty()
                .with(
                    "OVERLORD_ROOT",
                    host.world.root().join("nowhere").to_string_lossy(),
                )
                .with(
                    "OVERLORD_STATE_DIR",
                    host.world.state_dir().to_string_lossy(),
                )
                .with("PATH", "/nonexistent"),
            world: World::new(),
        },
        &node(),
        &["design"],
    );
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("overlord doctor --host --fix"), "{err}");
}

#[test]
fn the_childs_environment_is_toolss_alone_whatever_the_client_holds() {
    let host = host();
    let env = host
        .env
        .clone()
        .with("OVERLORD_TOKEN", "secret-token")
        .with("OVERLORD_URL", "http://127.0.0.1:1")
        .with("LAVISH_AXI_PORT", "4387");
    let exec = node().on("cli.mjs export", Ran::ok("export: {}\n"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_with(
            &env,
            &exec,
            &words(&["export", "a.html"]),
            &mut out,
            &mut err
        ),
        0
    );
    let calls = lavish_calls(&exec);
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert_eq!(
        vars.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "HOME",
            "LAVISH_AXI_NO_OPEN",
            "LAVISH_AXI_STATE_DIR",
            "LAVISH_AXI_TELEMETRY",
            "PATH"
        ]
    );
    assert!(!vars.contains_key("OVERLORD_TOKEN"));
    let node_dir = format!("{}/bin", host.env.get("OVERLORD_ROOT").unwrap());
    assert!(vars["PATH"].starts_with(&node_dir), "{}", vars["PATH"]);
}
