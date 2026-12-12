//! `overlord brief` in process: a session reads its own prompt file over the API, never another's, and the user names
//! the session.

use crate::tests::verb_support;

use crate::swarm::brief::session_prompt_path;
use crate::swarm::panes::brief_dir;
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/brief";

/// `overlord <args>` as `agent` (the user's shell when `None`): exit code and stdout.
fn run(world: &World, session: Option<&str>, args: &[&str]) -> (i32, String) {
    let mut cli = verb_support::Cli::new(world);
    cli.args(args);
    if let Some(session) = session {
        cli.env("OVERLORD_SESSION", session)
            .env("OVERLORD_KEY", KEY);
    }
    let out = cli.run();
    (out.code, out.stdout)
}

fn error(out: &str) -> Value {
    serde_json::from_str::<Value>(out).unwrap()["error"].clone()
}

fn world() -> World {
    let world = World::new();
    let (code, out) = run(&world, None, &["init", "--project", KEY, "--main", "Q"]);
    assert_eq!(code, 0, "{out}");
    let path = session_prompt_path(&brief_dir(KEY, &world.state_dir()), "Q");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "# Q's brief\n").unwrap();
    world
}

#[test]
fn a_session_reads_its_own_brief_and_never_anothers() {
    let world = world();
    assert_eq!(
        run(&world, Some("Q"), &["brief"]),
        (0, "# Q's brief\n".to_owned())
    );
    let (code, out) = run(&world, Some("Q"), &["brief", "--session", "Ann"]);
    assert_eq!(code, 1);
    assert_eq!(
        error(&out),
        json!("a brief is its own session's: you are Q, not Ann")
    );
}

#[test]
fn user_names_the_session_and_a_missing_brief_is_refused() {
    let world = world();
    assert_eq!(
        run(&world, None, &["brief", "--project", KEY, "--session", "Q"]),
        (0, "# Q's brief\n".to_owned())
    );
    let (code, out) = run(&world, None, &["brief", "--project", KEY]);
    assert_eq!(code, 1);
    assert_eq!(
        error(&out),
        json!("name the session whose brief to print: --session <name>")
    );
    let (code, out) = run(
        &world,
        None,
        &["brief", "--project", KEY, "--session", "Bob"],
    );
    assert_eq!(code, 1);
    assert_eq!(error(&out), json!(format!("Bob has no brief in {KEY}")));
}
