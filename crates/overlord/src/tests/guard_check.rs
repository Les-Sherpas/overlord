//! The hook entry end to end, through the CLI entry: `guard check` (the verdict and its reply shape) and `guard
//! launches` (the build detector the processing queue reads). The request shapes are the ones the guard's callers send
//! and the bench sends (`crates/overlord-testkit/src/bench/ts.rs` `GUARD_MIX`). Each run has a cleared environment, a
//! temp state dir and a `PATH` of `/usr/bin:/bin` (no `overlord` on it). The programs the guard probes are scripted,
//! never started: the rc snapshot (`bash -ic`) answers an rc that defines nothing, `git` answers as outside any
//! repository (every request's cwd is `/`, the workspace key `/t/w` no directory), `gh` as not installed. Real
//! programs would make the verdicts depend on the host: GitHub's runners ship a `gh` in `/usr/bin` whose start-up can
//! outlast the probe's timeout, and an Ubuntu `bash.bashrc` defines functions of its own.

use std::sync::Arc;

use crate::guard::DEFS_MARKER;
use crate::tests::verb_support;
use overlord_core::exec::{Exec, FakeExec, Ran};

use serde_json::{Value, json};

struct World {
    _programs: verb_support::Programs,
    world: overlord_testkit::World,
}

impl World {
    fn new() -> World {
        let world = overlord_testkit::World::new();
        let exec: Arc<dyn Exec> = Arc::new(
            FakeExec::new()
                .on("bash -ic", Ran::ok(format!("\n{DEFS_MARKER}\n")))
                .on(
                    "git ",
                    Ran::code(128).with_err(
                        "fatal: not a git repository (or any of the parent directories): .git",
                    ),
                )
                .otherwise(Ran::code(127).with_err("Executable not found in $PATH: \"gh\"")),
        );
        World {
            _programs: verb_support::programs(&world.state_dir(), exec),
            world,
        }
    }

    /// Runs `overlord <args>` with `stdin` in this process, returning (exit code, stdout, stderr).
    fn run(&self, env: &[(&str, &str)], args: &[&str], stdin: &str) -> (i32, String, String) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args)
            .env("PATH", "/usr/bin:/bin")
            .env("TZ", "UTC")
            .env("OVERLORD_NOW", "1764000000")
            .local_stdin(stdin);
        for (k, v) in env {
            cli.env(k, v);
        }
        let out = cli.run();
        (out.code, out.stdout, out.stderr)
    }

    /// `overlord init --project <key> --lead Q`, so the workspace's main row exists for the guard's reads.
    fn init(&self, key: &str) {
        let (code, out, err) = self.run(&[], &["init", "--project", key, "--main", "Q"], "");
        assert_eq!(code, 0, "init: {out}{err}");
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "a request is built from owned JSON literals at each call"
)]
fn request(tool: &str, input: Value, state: Value) -> String {
    json!({"tool": tool, "input": input, "cwd": "/", "agent_kind": null, "state": state})
        .to_string()
}

fn reply(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|e| panic!("not JSON ({e}): {out}"))
}

#[test]
fn an_unguarded_session_passes_every_call_and_chains_no_state() {
    let world = World::new();
    let (code, out, _) = world.run(
        &[],
        &["guard", "check"],
        &request("bash", json!({"command": "gh pr merge 5"}), Value::Null),
    );
    assert_eq!(code, 0);
    assert_eq!(
        reply(&out),
        json!({"block": false, "reason": null, "notify": null, "state": null})
    );
}

#[test]
fn a_sessions_merge_is_refused_with_one_line_saying_what_to_do() {
    let world = World::new();
    world.init("/t/w");
    let env = [("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", "/t/w")];
    let (code, out, _) = world.run(
        &env,
        &["guard", "check"],
        &request("bash", json!({"command": "gh pr merge 5"}), Value::Null),
    );
    assert_eq!(code, 0);
    let r = reply(&out);
    assert_eq!(r["block"], json!(true));
    let text = r["reason"].as_str().unwrap();
    assert!(
        text.starts_with(
            "merge guard: refused before it ran (rule `gh-pr-merge`): gh pr merge 5\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "The orchestrator calls a ready slot with `merge_call` and never merges by hand."
        ),
        "{text}"
    );
    assert!(!text.to_lowercase().contains("strike"), "{text}");
    assert_eq!(r["notify"], Value::Null);
    assert!(r["state"].is_object());
}

/// A `bash` call's request running `command`.
fn shell(command: &str) -> String {
    request("bash", json!({"command": command}), Value::Null)
}

#[test]
fn a_sessions_roles_overlord_verbs_are_refused_in_the_shell_naming_the_tool() {
    let world = World::new();
    world.init("/t/w");
    let ann = [
        ("OVERLORD_SESSION", "Ann"),
        ("OVERLORD_PROFILE", "worker"),
        ("OVERLORD_KEY", "/t/w"),
    ];
    let main_session = [
        ("OVERLORD_SESSION", "Q"),
        ("OVERLORD_PROFILE", "lead"),
        ("OVERLORD_MAIN", "1"),
        ("OVERLORD_KEY", "/t/w"),
    ];
    let check = |env: &[(&str, &str)], body: &str| {
        let (code, out, err) = world.run(env, &["guard", "check"], body);
        assert_eq!(code, 0, "{err}");
        reply(&out)
    };

    // A builder's ticket verb, behind a wrapper and options: refused, the tool named.
    let r = check(
        &ann,
        &shell("env FOO=1 overlord subject note --project /t/w --slug s1 --text done"),
    );
    assert_eq!(r["block"], json!(true), "{r}");
    let text = r["reason"].as_str().unwrap();
    assert!(
        text.starts_with("overlord guard: refused before it ran (rule `overlord-tool`)"),
        "{text}"
    );
    assert!(
        text.contains("`overlord subject note` is your tool `mcp__overlord_subject_note`"),
        "{text}"
    );
    assert!(!text.to_lowercase().contains("strike"), "{text}");

    // The main session's Keep in mind note.
    let r = check(
        &main_session,
        &shell("overlord pin add --text 'decided: x'"),
    );
    assert_eq!(r["block"], json!(true), "{r}");
    let text = r["reason"].as_str().unwrap();
    assert!(
        text.contains("`overlord pin add` is your tool `mcp__overlord_pin_add`"),
        "{text}"
    );

    // A verb no tool of its role covers passes; a mention is no call.
    for (env, body) in [
        (&ann[..], shell("overlord whoami")),
        (&ann[..], shell("echo 'run overlord subject note'")),
        (&main_session[..], shell("overlord cron enable --name scan")),
        (&ann[..], shell("overlord subject note --help")),
    ] {
        let r = check(env, &body);
        assert_eq!(r["block"], json!(false), "{body}: {r}");
    }
    // Another role's tool is not this role's: a builder's `pin add` is the verb's to refuse, not this rule's.
    let r = check(&ann, &shell("overlord pin add --text x"));
    assert_ne!(
        r["reason"].as_str().map(|t| t.contains("overlord-tool")),
        Some(true),
        "{r}"
    );

    // the user's shell is never checked.
    let r = check(&[], &shell("overlord pin add --text x"));
    assert_eq!(r["block"], json!(false), "{r}");
}

#[test]
fn the_state_carries_the_sessions_aliases_to_the_next_call() {
    let world = World::new();
    world.init("/t/w");
    let env = [("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", "/t/w")];
    let (_, first, _) = world.run(
        &env,
        &["guard", "check"],
        &request("bash", json!({"command": "alias g=gh"}), Value::Null),
    );
    let state = reply(&first)["state"].clone();
    assert!(state.is_object());

    let (_, chained, _) = world.run(
        &env,
        &["guard", "check"],
        &request("bash", json!({"command": "g pr merge 5"}), state),
    );
    assert_eq!(reply(&chained)["block"], json!(true));

    let (_, fresh, _) = world.run(
        &env,
        &["guard", "check"],
        &request("bash", json!({"command": "g pr merge 5"}), Value::Null),
    );
    assert_eq!(reply(&fresh)["block"], json!(false), "no state, no alias");
}

#[test]
fn a_state_this_build_cannot_read_starts_a_fresh_session() {
    let world = World::new();
    let env = [("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", "/t/w")];
    let (code, out, _) = world.run(
        &env,
        &["guard", "check"],
        &request(
            "bash",
            json!({"command": "ls"}),
            json!(["not", "a", "state"]),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(reply(&out)["block"], json!(false));
}

#[test]
fn a_request_that_is_not_an_object_is_refused_with_an_error_reply() {
    let world = World::new();
    let (code, out, _) = world.run(&[], &["guard", "check"], "[]");
    assert_eq!(code, 1);
    assert_eq!(
        reply(&out)["error"],
        json!("guard check: stdin is not a request: expected an object, got an array")
    );
}

#[test]
fn guard_launches_sees_a_build_and_not_a_listing() {
    let world = World::new();
    let env = [("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", "/t/w")];
    let build = json!({"command": "timeout 900 cargo test", "cwd": "/", "state": null}).to_string();
    let (code, out, _) = world.run(&env, &["guard", "launches"], &build);
    assert_eq!(code, 0);
    assert_eq!(reply(&out)["launches"], json!(true));

    let listing = json!({"command": "ls", "cwd": "/", "state": null}).to_string();
    let (_, out, _) = world.run(&env, &["guard", "launches"], &listing);
    assert_eq!(reply(&out)["launches"], json!(false));
}

#[test]
fn guard_launches_answers_false_for_an_unguarded_session() {
    let world = World::new();
    let build = json!({"command": "cargo test", "cwd": "/", "state": null}).to_string();
    let (_, out, _) = world.run(&[], &["guard", "launches"], &build);
    assert_eq!(reply(&out), json!({"launches": false, "state": null}));
}

/// The bench's mix (`GUARD_MIX`) passes for a session and for the main session, as the bench requires before it times them.
#[test]
fn the_bench_mix_passes_for_a_session_and_for_the_main() {
    let world = World::new();
    world.init("/bench/w");
    let mix = [
        ("bash", json!({"command": "ls"})),
        ("bash", json!({"command": "git status"})),
        ("bash", json!({"command": "gh pr view 1"})),
        ("bash", json!({"command": "overlord whoami"})),
        ("eval", json!({"code": "print(1)", "language": "py"})),
    ];
    for session in ["Ann", "Q"] {
        let env = [("OVERLORD_SESSION", session), ("OVERLORD_KEY", "/bench/w")];
        let mut state = Value::Null;
        for (tool, input) in &mix {
            let (code, out, err) = world.run(
                &env,
                &["guard", "check"],
                &json!({"tool": tool, "input": input, "cwd": world.world.root(), "agent_kind": null, "state": state})
                    .to_string(),
            );
            assert_eq!(code, 0, "{session}: {tool} {input}: {err}");
            let r = reply(&out);
            assert_eq!(r["block"], json!(false), "{session}: {tool} {input}: {r}");
            state = r["state"].clone();
        }
    }
}

#[test]
fn a_documentalist_is_refused_the_delivery_cycle_with_what_to_do_instead_and_a_worker_is_not() {
    let world = World::new();
    world.init("/t/w");
    let session = |name: &'static str, profile: &'static str| {
        [
            ("OVERLORD_SESSION", name),
            ("OVERLORD_PROFILE", profile),
            ("OVERLORD_KEY", "/t/w"),
        ]
    };
    let doc = session("Doc", "documentalist");
    for command in [
        "git commit -m x",
        "git push origin main",
        "gh pr create --title x --body y",
        "gh pr merge 5 --repo o/r",
        "gh api -X PATCH repos/o/r/issues/1 -f state=closed",
    ] {
        let (code, out, _) = world.run(&doc, &["guard", "check"], &shell(command));
        assert_eq!(code, 0, "{command}");
        let r = reply(&out);
        assert_eq!(r["block"], json!(true), "{command}: {out}");
        let text = r["reason"].as_str().unwrap();
        assert!(
            text.contains("overlord lavish") || text.contains("rule `gh-pr-merge`"),
            "{command}: {text}"
        );
    }
    let (_, out, _) = world.run(&doc, &["guard", "check"], &shell("git commit -m x"));
    let text = reply(&out)["reason"].as_str().unwrap().to_owned();
    assert!(
        text.starts_with(
            "documentalist guard: refused before it ran (rule `documentalist-delivery`): git commit -m x\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("worker ticket that follows this one"),
        "{text}"
    );
    // No overlordd answers the secret scan in this world, so a worker's commit waits on it (`guard-unavailable`):
    // never on the documentalist's rule.
    let worker = session("Ann", "worker");
    let (_, out, _) = world.run(&worker, &["guard", "check"], &shell("git commit -m x"));
    let text = reply(&out)["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!text.contains("documentalist-delivery"), "{out}");
    assert!(text.contains("(rule `guard-unavailable`)"), "{out}");
}
