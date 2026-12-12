//! The TS CLI suite's `verb` block: how a leaf's result, refusal or crash reaches stdout, stderr and the exit
//! code, through `Registry::run`. Its `-h` and usage-error cases need no verb and live with the parser
//! (`overlord_core::cli`). Plus the registry's own contract: `set`, a product tree with
//! code for every leaf, hidden verbs, and sync handlers running without a tokio runtime.
//!
//! Dropped: "any other error propagates: a bug is a crash" — Rust has no throw; an `Error::Internal` is the crash,
//! reported on stderr with exit 1 (the case below).
#![allow(clippy::as_conversions)]

use crate::cli::{Handler, LeafKind, Output, Registry};
use overlord_core::Error;
use overlord_core::cli::argv::Opts;
use overlord_testkit::World;
use serde_json::{Map, Value, json};

fn run(registry: &Registry, world: &World, argv: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = argv.iter().map(|a| (*a).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = registry.run(&argv, &world.env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// The baseline plus `boom` (fails with `fail`), `text` and `where` (keyed), as the TS test's tree.
fn tree(world: &World, fail: fn() -> Error) -> Registry {
    let mut registry = Registry::baseline(&world.env);
    let none = Opts::new;
    registry
        .add_hidden(
            "boom",
            LeafKind::Db,
            "",
            none(),
            Handler::sync(move |_| Err(fail())),
        )
        .unwrap();
    registry
        .add_hidden(
            "text",
            LeafKind::Db,
            "",
            none(),
            Handler::sync(|_| Ok(Output::Text("plain\ntext".into()))),
        )
        .unwrap();
    registry
        .add_hidden(
            "where",
            LeafKind::Keyed,
            "",
            none(),
            Handler::sync(|ctx| Ok(Output::Json(json!({ "key": ctx.args.str("key") })))),
        )
        .unwrap();
    registry
}

fn unused() -> Error {
    Error::internal("unused")
}

#[test]
fn results_print_as_json_strings_as_is() {
    let world = World::new();
    let registry = tree(&world, unused);
    assert_eq!(
        run(&registry, &world, &["where", "--project", "/k"]),
        (0, "{\n  \"key\": \"/k\"\n}\n".into(), String::new())
    );
    assert_eq!(
        run(&registry, &world, &["text"]),
        (0, "plain\ntext\n".into(), String::new())
    );
}

#[test]
fn refused_is_error_exit_1_needs_human_is_needs_with_detail_exit_2() {
    let world = World::new();
    let registry = tree(&world, || {
        let mut detail = Map::new();
        detail.insert("candidates".into(), json!(["A", "B"]));
        Error::needs_human("pick one", detail)
    });
    let (code, out, _) = run(&registry, &world, &["boom"]);
    assert_eq!(code, 2);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({ "needs": "pick one", "candidates": ["A", "B"] })
    );
    assert_eq!(
        out,
        "{\n  \"needs\": \"pick one\",\n  \"candidates\": [\n    \"A\",\n    \"B\"\n  ]\n}\n"
    );
}

#[test]
fn a_session_hosts_failures_are_error_exit_1_not_a_crash() {
    for fail in [
        (|| {
            Error::Unavailable(
                "overlordd is not running: no session-host socket at /nowhere".into(),
            )
        }) as fn() -> Error,
        || Error::NotFound("no rpc agent Ann".into()),
    ] {
        let world = World::new();
        let (code, out, err) = run(&tree(&world, fail), &world, &["boom"]);
        assert_eq!((code, err.as_str()), (1, ""));
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap(),
            json!({ "error": fail().message() })
        );
    }
}

#[test]
fn an_internal_error_is_a_crash_on_stderr_exit_1_never_a_polite_refusal() {
    let world = World::new();
    let (code, out, err) = run(&tree(&world, || Error::internal("bug")), &world, &["boom"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (1, "", "overlord: boom: bug\n")
    );
}

#[test]
fn a_keyed_verb_with_no_key_refuses_before_running() {
    let world = World::new();
    let (code, out, _) = run(&tree(&world, unused), &world, &["where"]);
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({ "error": "no workspace key: pass --project <key or name>, or run from a workspace's session" })
    );
}

#[test]
fn a_keyed_verb_resolves_a_workspace_name_or_refuses_an_unknown_one() {
    let world = World::new();
    let registry = tree(&world, unused);
    let (code, out, _) = run(&registry, &world, &["where", "--project", "nope"]);
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({ "error": "no workspace named 'nope': keys start with '/'; `overlord workspaces` lists both" })
    );
}

#[test]
fn set_gives_a_leaf_its_code_and_refuses_a_group_or_an_unknown_path() {
    let world = World::new();
    let mut registry = Registry::baseline(&world.env);
    registry
        .set("version", Handler::sync(|_| Ok(Output::Text("v".into()))))
        .unwrap();
    assert_eq!(
        run(&registry, &world, &["version"]),
        (0, "v\n".into(), String::new())
    );
    assert!(registry.set("subject bogus", Handler::Stub).is_err());
    assert!(registry.set("subject", Handler::Stub).is_err());
}

#[test]
fn the_product_tree_builds_only_with_code_for_every_leaf() {
    let world = World::new();
    let registry = crate::cli::registry(&world.env).unwrap();
    let (code, out, err) = run(&registry, &world, &["--help"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for verb in ["guard", "notify-sync", "whoami"] {
        assert!(out.contains(verb), "{verb} missing from the tree:\n{out}");
    }
}

#[test]
fn a_handler_reads_the_frozen_clock_under_test() {
    let world = World::new();
    let mut registry = Registry::baseline(&world.env);
    registry
        .add_hidden(
            "when",
            LeafKind::Bare,
            "",
            Opts::new(),
            Handler::sync(|ctx| {
                Ok(Output::Json(
                    json!({ "now": ctx.now, "clock": ctx.clock.now() }),
                ))
            }),
        )
        .unwrap();
    let frozen = World {
        env: world.env.clone().with("OVERLORD_NOW", "1764000000.5"),
        ..world
    };
    let (code, out, _) = run(&registry, &frozen, &["when"]);
    assert_eq!(code, 0);
    let got: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        got,
        json!({ "now": 1_764_000_000.5, "clock": 1_764_000_000.5 })
    );
    let bad = World {
        env: frozen.env.clone().with("OVERLORD_NOW", "soon"),
        ..frozen
    };
    let (code, _, err) = run(&registry, &bad, &["when"]);
    assert_eq!(code, 1);
    assert!(err.contains("OVERLORD_NOW=soon"), "{err}");
}

#[test]
fn a_sync_handler_runs_without_a_runtime_and_an_async_one_inside_one() {
    let world = World::new();
    let mut registry = Registry::baseline(&world.env);
    let none = Opts::new;
    registry
        .add_hidden(
            "sync-probe",
            LeafKind::Bare,
            "",
            none(),
            Handler::sync(|_| {
                Ok(Output::Json(json!(
                    tokio::runtime::Handle::try_current().is_ok()
                )))
            }),
        )
        .unwrap();
    registry
        .add_hidden(
            "async-probe",
            LeafKind::Bare,
            "",
            none(),
            Handler::async_fn(|_| async {
                Ok(Output::Json(json!(
                    tokio::runtime::Handle::try_current().is_ok()
                )))
            }),
        )
        .unwrap();
    assert_eq!(
        run(&registry, &world, &["sync-probe"]),
        (0, "false\n".into(), String::new())
    );
    assert_eq!(
        run(&registry, &world, &["async-probe"]),
        (0, "true\n".into(), String::new())
    );
}

#[test]
fn a_hidden_verb_runs_but_stays_out_of_help_and_choices() {
    let world = World::new();
    let mut registry = crate::cli::registry(&world.env).unwrap();
    let (code, out, _) = run(&registry, &world, &["-h"]);
    assert_eq!(code, 0);
    assert!(!out.contains("daemon"));
    let (code, _, err) = run(&registry, &world, &["bogus"]);
    assert_eq!(code, 2);
    assert!(!err.contains("daemon"), "{err}");
    let (code, out, _) = run(&registry, &world, &["daemon", "-h"]);
    assert_eq!(code, 0);
    assert!(out.contains("Usage: overlord daemon"), "{out}");
    assert!(
        !registry
            .paths()
            .iter()
            .any(|p| p.iter().any(|w| w == "daemon"))
    );
    assert!(
        registry
            .add_hidden("daemon", LeafKind::Bare, "", Opts::new(), Handler::Stub)
            .is_err()
    );
}
