//! `guard::builds::launches`, whole (no case left out). `BROKEN` is a probe whose
//! `branch` and `repo_root` return `Err(ProbeError("probe down"))` where TS's threw; plus one case of the plan's Task 4
//! where the error is reached: a probe whose `shell_defs` errs sends `launches` to the word scan.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::guard_support::{Broken, World, ann};
use crate::guard::builds::launches;
use crate::guard::{Defs, Probe};

/// Every checkout is `/repo`, on `feat`; the state directory is `/state`.
fn probe() -> World {
    World {
        repo_root: |_| Some("/repo".to_owned()),
        state_dir: "/state".to_owned(),
        ..World::default()
    }
}

/// Whether `launches` sends `command`, run at `/repo` on a fresh session, to `run_process`.
fn launched(command: &str, probe: &dyn Probe) -> bool {
    launches(command, "/repo", probe, &mut Defs::empty(), &ann())
}

static LAUNCH: &[&str] = &[
    "bun test ./test",
    "cd web && bun run lint",
    "bunx playwright test",
    "timeout 900 bun test ./test",
    "FOO=1 cargo build",
    "env CI=1 bun test",
    "nice -n 10 bun test",
    "docker build .",
    "node --test",
    "python3 -m pytest",
    "deno test",
    "go test ./...",
];

static NOT: &[&str] = &[
    "bun run scripts/x.ts",
    "git status",
    "ls",
    "cat package.json",
    "bun --version",
    "go version",
    "node app.js",
    "python3 -m http.server",
];

#[test]
fn sends_each_build_to_run_process() {
    let probe = probe();
    for command in LAUNCH {
        assert!(launched(command, &probe), "{command}");
    }
}

#[test]
fn lets_each_other_command_run_in_bash() {
    let probe = probe();
    for command in NOT {
        assert!(!launched(command, &probe), "{command}");
    }
}

#[test]
fn an_alias_of_the_session_s_rc_is_seen_through() {
    let mut defs = Defs::empty();
    defs.aliases.insert("t".to_owned(), "bun test".to_owned());
    assert!(launches("t ./test", "/repo", &probe(), &mut defs, &ann()));
}

#[test]
fn the_word_scan_when_the_checker_cannot_run_reads_the_same_table() {
    let inner = probe();
    let broken = Broken {
        inner: &inner,
        fails: &["branch", "repo_root"],
    };
    for command in [
        "timeout 900 bun test ./test",
        "FOO=1 cargo build",
        "cd web && bunx biome ci",
    ] {
        assert!(launched(command, &broken), "{command}");
    }
    assert!(!launched("git status", &broken));
}

#[test]
fn a_probe_error_reached_by_the_checker_sends_launches_to_the_word_scan() {
    let inner = probe();
    let broken = Broken {
        inner: &inner,
        fails: &["shell_defs"],
    };
    assert!(launched("cd web && bunx biome ci", &broken));
    assert!(launched("bun test ./test", &broken));
    assert!(!launched("git status", &broken));
    assert!(!launched("go version", &broken));
}
