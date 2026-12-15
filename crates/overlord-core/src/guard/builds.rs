//! What counts as a build: a compiler, a test runner, a linter or formatter, a package
//! manager's install or script. The processing queue's hook sends them to `run_process` (`launches`), reading
//! the executables the guard's interpreter resolves (wrappers, runners and aliases seen through).
//!
//! Left out: `table`, TS's name-record builder: the tables are `&[&str]` lists here. A probe read that fails sends
//! `launches` to the word scan, as TS's `catch` did for anything `checkBash` threw.

use super::rules::programs::PYTHON;
use super::{Defs, Hit, Probe, Rule, Run, Trace, Who, classify_bash};
use crate::processes::load::segments;

const BUILDS: &[&str] = &[
    "make",
    "gmake",
    "just",
    "cargo",
    "rustc",
    "ninja",
    "cmake",
    "gradle",
    "gradlew",
    "mvn",
    "tsc",
    "biome",
    "eslint",
    "prettier",
    "ruff",
    "black",
    "mypy",
    "pytest",
    "tox",
    "jest",
    "vitest",
    "playwright",
    "npm",
    "npx",
    "pnpm",
    "pnpx",
    "yarn",
    "bunx",
    "uv",
    "uvx",
    "pip",
    "pip3",
    "pipx",
    "poetry",
    "gcc",
    "g++",
    "clang",
    "xcodebuild",
    "dotnet",
];
const BUN_BUILDS: &[&str] = &[
    "test", "install", "i", "add", "remove", "rm", "update", "upgrade", "build", "x", "create",
    "init", "link", "unlink", "pm", "publish", "patch", "outdated",
];
const DENO_BUILDS: &[&str] = &[
    "test", "fmt", "lint", "compile", "install", "bench", "task", "check",
];
const PYTHON_MODULES: &[&str] = &[
    "pytest", "pip", "build", "black", "ruff", "mypy", "unittest", "venv", "tox", "isort",
    "flake8", "pylint", "twine",
];
const GO_READS: &[&str] = &["version", "env", "doc", "help"];
/// A program asked only its version or its help does no work. `-v` is not one of them: it is version for some tools
/// and "verbose" for the test runners and formatters this rule exists to refuse.
const ASKS_ONLY: &[&str] = &["-V", "--version", "-h", "--help"];

/// Whether `name` is in `table` (TS `table[name] === true`).
fn has(table: &[&str], name: &str) -> bool {
    table.contains(&name)
}

/// Whether `name args` is a build, a test, an install or a formatter.
pub fn builds<S: AsRef<str>>(name: &str, args: &[S]) -> bool {
    if let [only] = args
        && has(ASKS_ONLY, only.as_ref())
    {
        return false;
    }
    if has(BUILDS, name) {
        return true;
    }
    let sub = args.first().map_or("", AsRef::as_ref);
    if name == "go" {
        return !has(GO_READS, sub);
    }
    if name == "deno" {
        return has(DENO_BUILDS, sub);
    }
    if name == "bun" {
        let target = args.get(1);
        return has(BUN_BUILDS, sub)
            || (sub == "run" && target.is_some_and(|t| !t.as_ref().contains('/')));
    }
    if name == "node" {
        return args.iter().any(|a| a.as_ref() == "--test");
    }
    if PYTHON.is_match(name) {
        return args
            .iter()
            .position(|a| a.as_ref() == "-m")
            .is_some_and(|at| has(PYTHON_MODULES, args.get(at + 1).map_or("", AsRef::as_ref)));
    }
    false
}

/// What the queue sends to `run_process` beyond the builds: the old overlord's launchers the build list has no
/// reason to name.
const QUEUE_ONLY: &[&str] = &[
    "docker",
    "podman",
    "swift",
    "terraform",
    "rake",
    "bundle",
    "mix",
    "nix",
    "nix-build",
    "rustfmt",
    "gofmt",
    "mvnw",
];

/// The verdict rule a launch reads as: never a refusal of the merge guard, only the queue's redirection.
pub(crate) const LAUNCH_RULE: Rule = Rule::ProcessQueue;

fn launch<S: AsRef<str>>(name: &str, args: &[S]) -> bool {
    builds(name, args) || has(QUEUE_ONLY, name)
}

/// Whether a bash command starts a build, a test, a formatter or a dev server: any executable the guard's interpreter
/// reaches (through `timeout`, `env`, `nice`, `bunx`, an alias of the session's rc) is one. When a probe read fails,
/// the plain word scan of each segment, its leading assignments and wrappers dropped (`bunx` and `npx` are builds by
/// themselves). Nothing is recorded: the command has not been let through, the guard's own check does that.
pub fn launches(
    command: &str,
    cwd: &str,
    probe: &dyn Probe,
    defs: &mut Defs,
    who: &Who<'_>,
) -> bool {
    let policy = |run: &Run| match run {
        Run::Exec { name, args, .. } if launch(name, args) => {
            let mut matched = name.clone();
            for arg in args {
                matched.push(' ');
                matched.push_str(arg);
            }
            Some(Hit {
                rule: LAUNCH_RULE,
                matched,
                in_text: false,
            })
        }
        _ => None,
    };
    let mut trace = Trace {
        runs: Vec::new(),
        policy: Some(&policy),
    };
    match classify_bash(command, cwd, probe, defs, who, Some(&mut trace)) {
        Ok(hit) => hit.is_some_and(|hit| hit.rule == LAUNCH_RULE),
        Err(_) => segments(command).iter().any(|words| {
            let first = words.first().copied().unwrap_or("");
            let base = first.rsplit('/').next().unwrap_or(first);
            launch(base, words.get(1..).unwrap_or(&[]))
        }),
    }
}
